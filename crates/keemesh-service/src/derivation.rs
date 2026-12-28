//! Watching a key derivation, and running only one at a time (KDBX-07).

use std::{
    sync::{
        Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use keemesh_core::crypto::{Control, Progress};

use crate::error::Result;

/// How often a waiting job looks whether it was cancelled.
const LOOK: Duration = Duration::from_millis(50);

/// The connection between the window and a job in another thread.
///
/// The window keeps one and the job gets the same one, usually in an
/// [`std::sync::Arc`].
///
/// Argon2 cannot be stopped while it runs. After [`JobControl::cancel`] the
/// window therefore does not wait for the job: it closes the dialog and
/// ignores the result, which is [`keemesh_core::Error::Cancelled`] as soon as
/// it comes.
#[derive(Debug, Default)]
pub struct JobControl {
    is_cancelled: AtomicBool,
    progress: Mutex<Option<Progress>>,
}

impl JobControl {
    /// Cancels the job.
    pub fn cancel(&self) {
        self.is_cancelled.store(true, Ordering::Relaxed);
    }

    /// What the key derivation has reported last, or `None` before it starts.
    #[must_use]
    pub fn last_progress(&self) -> Option<Progress> {
        *self.lock()
    }

    fn lock(&self) -> MutexGuard<'_, Option<Progress>> {
        self.progress.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Control for JobControl {
    fn is_cancelled(&self) -> bool {
        self.is_cancelled.load(Ordering::Relaxed)
    }

    fn progress(&self, progress: Progress) {
        *self.lock() = Some(progress);
    }
}

/// A place that only one job can have.
struct Place {
    is_taken: Mutex<bool>,
    is_free: Condvar,
}

/// The place for a key derivation. All sessions share it: a derivation that
/// was cancelled still holds its working memory until it ends, and a second
/// one beside it would need as much again.
static DERIVATION: Place = Place {
    is_taken: Mutex::new(false),
    is_free: Condvar::new(),
};

/// Runs a key derivation as soon as no other one is running. A job that is
/// cancelled while it waits ends at once.
pub(crate) fn run_alone<T>(
    control: &dyn Control,
    derive: impl FnOnce() -> keemesh_core::Result<T>,
) -> Result<T> {
    let _taken = DERIVATION.take(control)?;
    Ok(derive()?)
}

impl Place {
    fn take(&'static self, control: &dyn Control) -> Result<Taken> {
        let mut is_taken = self.lock();
        while *is_taken {
            check(control)?;
            let result = self.is_free.wait_timeout(is_taken, LOOK);
            is_taken = result.unwrap_or_else(PoisonError::into_inner).0;
        }
        check(control)?;
        *is_taken = true;
        Ok(Taken(self))
    }

    fn lock(&self) -> MutexGuard<'_, bool> {
        self.is_taken.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Frees the place on release, also if the derivation has ended the thread.
struct Taken(&'static Place);

impl Drop for Taken {
    fn drop(&mut self) {
        *self.0.lock() = false;
        self.0.is_free.notify_one();
    }
}

/// An error if the job was cancelled.
pub(crate) fn check(control: &dyn Control) -> Result<()> {
    if control.is_cancelled() {
        Err(keemesh_core::Error::Cancelled.into())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Error;
    use keemesh_core::crypto::NoControl;
    use std::{
        sync::{
            Arc,
            atomic::{AtomicU32, Ordering::SeqCst},
        },
        thread,
        time::Instant,
    };

    /// The other tests of the crate derive keys as well and share the place
    /// with these, so nothing here can rely on it being free.
    #[test]
    fn derivations_never_run_at_the_same_time() {
        static RUNNING: AtomicU32 = AtomicU32::new(0);
        thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    run_alone(&NoControl, || {
                        assert_eq!(RUNNING.fetch_add(1, SeqCst), 0);
                        thread::sleep(Duration::from_millis(5));
                        assert_eq!(RUNNING.fetch_sub(1, SeqCst), 1);
                        Ok(())
                    })
                    .unwrap();
                });
            }
        });
    }

    #[test]
    fn a_waiting_job_can_be_cancelled() {
        let running = Arc::new(AtomicBool::new(false));
        let long = {
            let running = Arc::clone(&running);
            thread::spawn(move || {
                run_alone(&NoControl, || {
                    running.store(true, SeqCst);
                    thread::sleep(Duration::from_secs(2));
                    Ok(Instant::now())
                })
            })
        };
        while !running.load(SeqCst) {
            thread::sleep(Duration::from_millis(1));
        }
        let control = Arc::new(JobControl::default());
        let waiting = {
            let control = Arc::clone(&control);
            thread::spawn(move || {
                let result = run_alone(&*control, || -> keemesh_core::Result<()> {
                    panic!("it must not start")
                });
                (result, Instant::now())
            })
        };
        thread::sleep(Duration::from_millis(100));
        control.cancel();
        let (result, cancelled_at) = waiting.join().unwrap();
        assert_eq!(result, Err(Error::Core(keemesh_core::Error::Cancelled)));
        assert!(cancelled_at < long.join().unwrap().unwrap());
    }

    #[test]
    fn a_derivation_that_ends_its_thread_frees_the_place() {
        let end = || {
            run_alone(&NoControl, || -> keemesh_core::Result<()> {
                panic!("on purpose")
            })
        };
        assert!(thread::spawn(end).join().is_err());
        assert_eq!(run_alone(&NoControl, || Ok(1)), Ok(1));
    }

    #[test]
    fn the_window_sees_the_progress() {
        let control = JobControl::default();
        assert_eq!(control.last_progress(), None);
        control.progress(Progress::Running);
        assert_eq!(control.last_progress(), Some(Progress::Running));
        assert!(!control.is_cancelled());
        control.cancel();
        assert!(control.is_cancelled());
    }
}
