//! Calls of the system that may never come back (SYNC-05).
//!
//! If the server of a network drive is gone, a call for a file on it can hang
//! for hours, and nothing can end it. So a thread of its own makes the calls,
//! and whoever waits for it stops waiting after a while.
//!
//! What follows from that:
//!
//! * The thread stays behind until the system gives its call back, together with
//!   what it needs for it. A second one for the same target would hang as well,
//!   so there is none until then: a target that hangs is not reachable.
//! * The call can still happen, at any time. Whoever has called hears that the
//!   result is unknown, and never again of this call. What comes later is thrown
//!   away and proves nothing.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::Duration,
};

use keemesh_core::crypto::{self, Progress};
use keemesh_sync::target::{Control, Moment, Result, TargetError};

use crate::control;

/// How often the caller looks whether the sync was cancelled.
const SLICE: Duration = Duration::from_millis(50);

/// How long a call may take without a sign of life. In numbers of [`SLICE`]: a
/// computer that sleeps or is busy with something else does not count then.
#[derive(Debug, Clone, Copy)]
pub(super) struct Patience {
    pub(super) slices: u32,
    /// The same after the sync was cancelled. The call gets the chance to end in
    /// good order.
    pub(super) slices_after_cancellation: u32,
}

impl Patience {
    /// 30 seconds, and 2 after a cancellation. The first call for a drive that
    /// sleeps can take ten seconds and more, so no call gets less.
    pub(super) const USUAL: Self = Self {
        slices: 600,
        slices_after_cancellation: 40,
    };
}

/// The targets whose thread has been left behind.
static LEFT_BEHIND: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

fn left_behind() -> MutexGuard<'static, BTreeSet<PathBuf>> {
    LEFT_BEHIND.lock().unwrap_or_else(PoisonError::into_inner)
}

type Request<T> = Box<dyn FnOnce(&mut T) + Send>;

/// A thread that owns something and does everything with it.
pub(super) struct Worker<T> {
    /// `None` if the thread was left behind, now or by an earlier worker.
    requests: Option<Sender<Request<T>>>,
    /// What tells it from the workers of other targets.
    path: PathBuf,
    /// Whether this one was left behind. Only changed under [`LEFT_BEHIND`].
    is_left_behind: Arc<AtomicBool>,
    patience: Patience,
}

impl<T: 'static> Worker<T> {
    /// Starts a thread. `create` runs in it before the first call.
    pub(super) fn start(
        path: &Path,
        patience: Patience,
        create: impl FnOnce() -> T + Send + 'static,
    ) -> Self {
        let is_left_behind = Arc::new(AtomicBool::new(false));
        let mut worker = Self {
            requests: None,
            path: path.to_owned(),
            is_left_behind: Arc::clone(&is_left_behind),
            patience,
        };
        if left_behind().contains(path) {
            return worker;
        }
        let (sender, requests) = mpsc::channel::<Request<T>>();
        let stay = Stay {
            path: path.to_owned(),
            is_left_behind,
        };
        #[cfg(test)]
        let clock = control::breaks::clock();
        let run = move || {
            #[cfg(test)]
            control::breaks::set_clock(clock);
            // Released last, whatever happens.
            let _stay = stay;
            let mut owned = create();
            while let Ok(request) = requests.recv() {
                request(&mut owned);
            }
        };
        if thread::Builder::new().spawn(run).is_ok() {
            worker.requests = Some(sender);
        }
        worker
    }

    /// Lets the thread do something and waits for the result.
    ///
    /// The `Control` that `act` gets is the one of the program and passes on a
    /// cancellation. Every question to it is a sign of life.
    ///
    /// # Errors
    ///
    /// The one of `act`. If the thread is left behind, a call that `changes`
    /// something has an unknown result, and every other one simply was not
    /// answered. All later ones are [`TargetError::NotReachable`].
    pub(super) fn call<R: Send + 'static>(
        &mut self,
        control: &dyn Control,
        changes: bool,
        act: impl FnOnce(&mut T, &dyn Control) -> Result<R> + Send + 'static,
    ) -> Result<R> {
        if control.is_cancelled() {
            return Err(TargetError::Cancelled);
        }
        let relay = Arc::new(Relay::default());
        let (sender, answer) = mpsc::channel();
        let request = {
            let relay = Arc::clone(&relay);
            Box::new(move |owned: &mut T| {
                // Nobody listens if the thread was left behind.
                let _ = sender.send(act(owned, &*relay));
            })
        };
        let Some(requests) = &self.requests else {
            return Err(TargetError::NotReachable);
        };
        if requests.send(request).is_err() {
            return Err(TargetError::NotReachable);
        }
        match self.wait(&answer, &relay, control) {
            Some(result) => result,
            None if changes => Err(TargetError::Unknown),
            None if control.is_cancelled() => Err(TargetError::Cancelled),
            None => Err(TargetError::NotReachable),
        }
    }

    fn wait<R>(&mut self, answer: &Receiver<R>, relay: &Relay, control: &dyn Control) -> Option<R> {
        let mut signs = relay.signs();
        let mut waited: u32 = 0;
        loop {
            match answer.recv_timeout(SLICE) {
                Ok(result) => return Some(result),
                Err(RecvTimeoutError::Timeout) => {}
                // The thread has ended in the middle.
                Err(RecvTimeoutError::Disconnected) => {
                    self.requests = None;
                    return None;
                }
            }
            waited = waited.saturating_add(1);
            if signs != relay.signs() {
                signs = relay.signs();
                waited = 0;
            }
            let mut longest = self.patience.slices;
            if control.is_cancelled() {
                relay.is_cancelled.store(true, Ordering::Relaxed);
                longest = self.patience.slices_after_cancellation;
            }
            if waited >= longest {
                return self.leave_behind(answer);
            }
        }
    }

    /// Gives the thread up, unless its answer has come at the last moment.
    fn leave_behind<R>(&mut self, answer: &Receiver<R>) -> Option<R> {
        let mut all = left_behind();
        if let Ok(result) = answer.try_recv() {
            return Some(result);
        }
        self.is_left_behind.store(true, Ordering::Relaxed);
        all.insert(self.path.clone());
        self.requests = None;
        None
    }
}

/// Makes room for the next thread when this one ends.
struct Stay {
    path: PathBuf,
    is_left_behind: Arc<AtomicBool>,
}

impl Drop for Stay {
    fn drop(&mut self) {
        let mut all = left_behind();
        if self.is_left_behind.load(Ordering::Relaxed) {
            all.remove(&self.path);
        }
    }
}

/// The connection between the caller and the thread for one call.
#[derive(Debug, Default)]
struct Relay {
    is_cancelled: AtomicBool,
    signs: AtomicU64,
}

impl Relay {
    fn signs(&self) -> u64 {
        self.signs.load(Ordering::Relaxed)
    }
}

impl crypto::Control for Relay {
    fn is_cancelled(&self) -> bool {
        self.signs.fetch_add(1, Ordering::Relaxed);
        self.is_cancelled.load(Ordering::Relaxed)
    }

    fn progress(&self, _: Progress) {}
}

impl Control for Relay {
    fn now(&self) -> Moment {
        control::now()
    }

    fn uptime(&self) -> Duration {
        control::uptime()
    }

    fn pause(&self, duration: Duration) {
        control::pause(duration, self);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::Sender;

    use super::*;
    use crate::JobControl;

    /// Shorter than any test wants to wait, but not less than two slices: one
    /// alone would leave no time for a sign of life.
    const SHORT: Patience = Patience {
        slices: 4,
        slices_after_cancellation: 2,
    };

    const LONG: Patience = Patience {
        slices: u32::MAX,
        slices_after_cancellation: 2,
    };

    fn worker(name: &str, patience: Patience) -> Worker<u32> {
        Worker::start(Path::new(name), patience, || 1)
    }

    /// A call that ends as soon as the test says so.
    fn hang(
        worker: &mut Worker<u32>,
        control: &JobControl,
        changes: bool,
    ) -> (Result<u32>, Sender<()>) {
        let (release, wait) = mpsc::channel::<()>();
        let result = worker.call(control, changes, move |number, _| {
            let _ = wait.recv();
            *number += 1;
            Ok(*number)
        });
        (result, release)
    }

    fn is_blocked(name: &str) -> bool {
        left_behind().contains(Path::new(name))
    }

    #[test]
    fn the_thread_keeps_what_it_owns() {
        let control = JobControl::default();
        let mut worker = worker("keeps", Patience::USUAL);
        for expected in 2..5 {
            let result = worker.call(&control, true, |number, _| {
                *number += 1;
                Ok(*number)
            });
            assert_eq!(result, Ok(expected));
        }
        let error = worker.call(&control, true, |_, _| Err::<(), _>(TargetError::Full));
        assert_eq!(error, Err(TargetError::Full));
    }

    /// Whether something can have happened decides about the error (SYNC-29b).
    #[test]
    fn a_call_that_hangs_is_left_behind() {
        for (name, changes, expected) in [
            ("changes", true, TargetError::Unknown),
            ("reads", false, TargetError::NotReachable),
        ] {
            let control = JobControl::default();
            let mut first = worker(name, SHORT);
            let (result, release) = hang(&mut first, &control, changes);
            assert_eq!(result, Err(expected));
            // Nobody asks this thread or one more for the same target.
            let ask = |worker: &mut Worker<u32>| worker.call(&control, true, |_, _| Ok(()));
            let mut second = worker(name, SHORT);
            let mut other = worker("other", SHORT);
            assert_eq!(ask(&mut first), Err(TargetError::NotReachable));
            assert_eq!(ask(&mut second), Err(TargetError::NotReachable));
            assert_eq!(ask(&mut other), Ok(()));

            // The system gives the call back.
            release.send(()).unwrap();
            while is_blocked(name) {
                thread::sleep(SLICE);
            }
            // The old ones stay as they are: what they knew is not true any more.
            assert_eq!(ask(&mut first), Err(TargetError::NotReachable));
            assert_eq!(ask(&mut second), Err(TargetError::NotReachable));
            assert_eq!(ask(&mut worker(name, SHORT)), Ok(()));
        }
    }

    #[test]
    fn a_cancelled_sync_does_not_wait_for_a_call_that_hangs() {
        for (name, changes, expected) in [
            ("cancelled change", true, TargetError::Unknown),
            ("cancelled look", false, TargetError::Cancelled),
        ] {
            let control = JobControl::default();
            let mut worker = worker(name, LONG);
            let (result, release) = thread::scope(|scope| {
                let hanging = scope.spawn(|| hang(&mut worker, &control, changes));
                thread::sleep(SLICE * 2);
                assert!(!hanging.is_finished());
                control.cancel();
                hanging.join().unwrap()
            });
            assert_eq!(result, Err(expected));
            drop(release);
        }
    }

    #[test]
    fn nothing_begins_after_a_cancellation() {
        let control = JobControl::default();
        control.cancel();
        let begin = |_: &mut u32, _: &dyn Control| -> Result<()> { panic!("it must not begin") };
        let result = worker("begins", LONG).call(&control, true, begin);
        assert_eq!(result, Err(TargetError::Cancelled));
    }

    /// It ends in good order if it can, and its answer counts.
    #[test]
    fn a_call_hears_of_the_cancellation() {
        let control = Arc::new(JobControl::default());
        let result = worker("hears", LONG).call(&*control, true, {
            let control = Arc::clone(&control);
            move |_, relay| {
                control.cancel();
                relay.pause(Duration::from_secs(100_000));
                Err::<(), _>(TargetError::Cancelled)
            }
        });
        assert_eq!(result, Err(TargetError::Cancelled));
        assert!(!is_blocked("hears"));
    }

    /// A large file takes longer than the patience for one call.
    #[test]
    fn a_call_with_signs_of_life_may_take_long() {
        const PATIENCE: Patience = Patience {
            slices: 20,
            slices_after_cancellation: 0,
        };
        let control = JobControl::default();
        let result = worker("slow", PATIENCE).call(&control, false, |_, control| {
            for _ in 0..30 {
                thread::sleep(SLICE);
                assert!(!crypto::Control::is_cancelled(control));
            }
            Ok(())
        });
        assert_eq!(result, Ok(()));
    }

    #[test]
    fn a_thread_that_ends_in_a_call_blocks_nobody() {
        let control = JobControl::default();
        let mut first = worker("ends", LONG);
        let end = |_: &mut u32, _: &dyn Control| -> Result<()> { panic!("on purpose") };
        assert_eq!(first.call(&control, true, end), Err(TargetError::Unknown));
        let again = first.call(&control, true, |_, _| Ok(()));
        assert_eq!(again, Err(TargetError::NotReachable));
        assert_eq!(
            worker("ends", LONG).call(&control, true, |_, _| Ok(())),
            Ok(())
        );
    }
}
