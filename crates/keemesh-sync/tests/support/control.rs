//! The connection of a call to the user, for tests.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, SystemTime},
};

use keemesh_core::crypto::Progress;
use keemesh_sync::target::{Control, Moment};

/// Cancels when it is told to, and its time stands still until it is told to go
/// on. So nothing here depends on how fast the computer is.
#[derive(Debug, Clone, Default)]
pub(crate) struct User {
    is_cancelled: Arc<AtomicBool>,
    /// Milliseconds.
    uptime: Arc<AtomicU64>,
}

impl User {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn cancel(&self) {
        self.is_cancelled.store(true, Ordering::SeqCst);
    }

    /// Lets the time go on.
    pub(crate) fn wait(&self, duration: Duration) {
        let milliseconds = u64::try_from(duration.as_millis()).unwrap();
        self.uptime.fetch_add(milliseconds, Ordering::SeqCst);
    }

    /// Makes a call that waits for something that does not come. From the moment on
    /// at which it `waits`, every millisecond is a second for it.
    pub(crate) fn hurry<R: Send>(
        &self,
        waits: impl Fn() -> bool,
        call: impl FnOnce() -> R + Send,
    ) -> R {
        thread::scope(|scope| {
            let call = scope.spawn(call);
            while !call.is_finished() {
                if waits() {
                    self.wait(Duration::from_secs(1));
                }
                thread::sleep(Duration::from_millis(1));
            }
            call.join().unwrap()
        })
    }
}

impl keemesh_core::crypto::Control for User {
    fn is_cancelled(&self) -> bool {
        self.is_cancelled.load(Ordering::SeqCst)
    }

    fn progress(&self, _: Progress) {}
}

impl Control for User {
    fn now(&self) -> Moment {
        SystemTime::now().into()
    }

    fn uptime(&self) -> Duration {
        Duration::from_millis(self.uptime.load(Ordering::SeqCst))
    }

    fn pause(&self, duration: Duration) {
        self.wait(duration);
    }
}
