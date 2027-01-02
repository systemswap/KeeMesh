//! Long work in threads of its own (ARC-05).

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
};

/// What is done with the result of a job, in the thread of the window.
type Continuation<D> = Box<dyn FnOnce(&mut D) + Send>;

/// What comes from the other threads.
enum Message<D> {
    /// A job has ended.
    Ended(Continuation<D>),
    /// Something was heard, see [`Jobs::listen`] and [`Mailbox::post`].
    Heard(Continuation<D>),
}

/// The way from a job that is still running to the thread of the window.
pub(crate) struct Mailbox<D> {
    sender: Sender<Message<D>>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl<D> Mailbox<D> {
    /// Lets something happen in the thread of the window, and does not wait for
    /// it. What is posted while the window goes away is dropped.
    pub(crate) fn post(&self, act: impl FnOnce(&mut D) + Send + 'static) {
        if self.sender.send(Message::Heard(Box::new(act))).is_ok() {
            (self.wake)();
        }
    }
}

/// Does work that must not take the program with it, such as decoding a
/// picture of unknown origin. `None` if it has ended with a panic.
///
/// This is the only place that catches one.
pub(crate) fn guarded<T>(work: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(work)).ok()
}

/// Runs jobs and brings their results back to the thread of the window.
///
/// `D` is what the results are given to. A job does not know it: it computes
/// a value, and a second function takes the value over.
pub(crate) struct Jobs<D> {
    sender: Sender<Message<D>>,
    results: Receiver<Message<D>>,
    wake: Arc<dyn Fn() + Send + Sync>,
    running: usize,
}

impl<D: 'static> Jobs<D> {
    /// `wake` is called in the thread of a job whenever a result is ready. It
    /// has to see to it that [`Jobs::next`] is called in the other one.
    pub(crate) fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (sender, results) = channel();
        Self {
            sender,
            results,
            wake: Arc::new(wake),
            running: 0,
        }
    }

    /// Runs `work` in another thread and `then` with its result in this one.
    ///
    /// The result is `None` if the work has ended with a panic or no thread
    /// could be started. `then` runs in every case: a save that ends in this
    /// way is a save that has failed, and the user has to know it.
    pub(crate) fn run<T: Send + 'static>(
        &mut self,
        work: impl FnOnce() -> T + Send + 'static,
        then: impl FnOnce(&mut D, Option<T>) + Send + 'static,
    ) {
        self.running += 1;
        let (sender, wake) = (self.sender.clone(), Arc::clone(&self.wake));
        // Shared, so that it is still there if no thread can be started.
        let then = Arc::new(std::sync::Mutex::new(Some(then)));
        let in_thread = Arc::clone(&then);
        let deliver = move |result: Option<T>| {
            let then = in_thread.lock().ok().and_then(|mut then| then.take());
            if let Some(then) = then {
                // The other end is gone only after the window.
                let _ = sender.send(Message::Ended(Box::new(move |desk| then(desk, result))));
                wake();
            }
        };
        let started = thread::Builder::new()
            .name("job".to_owned())
            .spawn(move || {
                deliver(guarded(work));
            });
        if started.is_err()
            && let Some(then) = then.lock().ok().and_then(|mut then| then.take())
        {
            let then: Continuation<D> = Box::new(move |desk| then(desk, None));
            let _ = self.sender.send(Message::Ended(then));
            (self.wake)();
        }
    }

    /// Takes one thing after the other out of `source`, in another thread,
    /// and gives each of them to `then` in this one. It goes on until nothing
    /// comes any more or the window is gone.
    ///
    /// # Errors
    ///
    /// No thread could be started: nothing will be heard.
    pub(crate) fn listen<T: Send + 'static>(
        &self,
        source: impl Iterator<Item = T> + Send + 'static,
        then: fn(&mut D, T),
    ) -> std::io::Result<()> {
        let (sender, wake) = (self.sender.clone(), Arc::clone(&self.wake));
        thread::Builder::new()
            .name("listener".to_owned())
            .spawn(move || {
                for item in source {
                    let then: Continuation<D> = Box::new(move |desk| then(desk, item));
                    if sender.send(Message::Heard(then)).is_err() {
                        break;
                    }
                    wake();
                }
            })?;
        Ok(())
    }

    /// For a job that needs the thread of the window before it ends. What it
    /// posts comes before its result.
    pub(crate) fn mailbox(&self) -> Mailbox<D> {
        Mailbox {
            sender: self.sender.clone(),
            wake: Arc::clone(&self.wake),
        }
    }

    /// The next result that is ready, or what was heard.
    pub(crate) fn next(&mut self) -> Option<Continuation<D>> {
        match self.results.try_recv().ok()? {
            Message::Ended(then) => {
                self.running = self.running.saturating_sub(1);
                Some(then)
            }
            Message::Heard(then) => Some(then),
        }
    }

    /// How many jobs have not given their result yet. For tests.
    #[cfg(test)]
    pub(crate) fn running(&self) -> usize {
        self.running
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn all(jobs: &mut Jobs<Vec<String>>) -> Vec<String> {
        let mut results = Vec::new();
        while jobs.running() > 0 {
            match jobs.next() {
                Some(take_over) => take_over(&mut results),
                None => thread::sleep(Duration::from_millis(1)),
            }
        }
        results
    }

    #[test]
    fn the_result_comes_back() {
        let (woken, wakes) = channel();
        let mut jobs = Jobs::new(move || woken.send(()).unwrap());
        jobs.run(
            || 2 + 3,
            |results: &mut Vec<String>, sum| results.push(format!("{sum:?}")),
        );
        assert_eq!(all(&mut jobs), ["Some(5)"]);
        // The result is there before the window is woken for it.
        wakes.recv_timeout(Duration::from_secs(60)).unwrap();
    }

    #[test]
    fn what_is_heard_comes_one_after_the_other_and_is_no_job() {
        let (woken, wakes) = channel();
        let mut jobs = Jobs::new(move || woken.send(()).unwrap());
        let heard = |results: &mut Vec<String>, item: &str| results.push(item.to_owned());
        jobs.listen(["one", "two"].into_iter(), heard).unwrap();
        for _ in 0..2 {
            wakes.recv_timeout(Duration::from_secs(60)).unwrap();
        }
        assert_eq!(jobs.running(), 0);
        let mut results = Vec::new();
        while let Some(take_over) = jobs.next() {
            take_over(&mut results);
        }
        assert_eq!(results, ["one", "two"]);
    }

    #[test]
    fn what_a_job_posts_comes_before_its_result() {
        let mut jobs = Jobs::new(|| {});
        let mailbox = jobs.mailbox();
        let work = move || mailbox.post(|results: &mut Vec<String>| results.push("post".into()));
        jobs.run(work, |results, _| results.push("end".into()));
        assert_eq!(all(&mut jobs), ["post", "end"]);
    }

    #[test]
    fn a_job_that_panics_still_ends() {
        let mut jobs = Jobs::new(|| {});
        let work = || -> u8 { panic!("this is part of the test") };
        jobs.run(work, |results: &mut Vec<String>, value| {
            results.push(format!("{value:?}"))
        });
        assert_eq!(all(&mut jobs), ["None"]);
    }
}
