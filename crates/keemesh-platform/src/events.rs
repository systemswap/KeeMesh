//! What the system announces and for which a password manager locks (SEC-02).

use std::{
    fmt,
    sync::mpsc::{Receiver, channel},
};

/// Something after which somebody else can sit at the computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemEvent {
    /// The screen was locked, or the screen saver has started.
    ScreenLocked,
    /// The computer goes to standby.
    GoingToSleep,
    /// The user signs out, or the computer shuts down or restarts.
    SessionEnding,
    /// Another user has come to the screen, or another virtual terminal.
    UserSwitched,
}

impl SystemEvent {
    /// Every event.
    pub const ALL: [Self; 4] = [
        Self::ScreenLocked,
        Self::GoingToSleep,
        Self::SessionEnding,
        Self::UserSwitched,
    ];
}

/// Lets the system wait. It goes on as soon as this is dropped.
///
/// The program keeps it until everything is saved and locked. The system does
/// not wait for ever: it is usually five seconds before standby and before the
/// end, and one second when the user signs out.
#[derive(Default)]
pub struct Delay(Option<Box<dyn FnOnce() + Send>>);

impl Delay {
    /// A delay that ends with a call of `release`. [`Delay::default`] delays
    /// nothing.
    pub fn new(release: impl FnOnce() + Send + 'static) -> Self {
        Self(Some(Box::new(release)))
    }
}

impl Drop for Delay {
    fn drop(&mut self) {
        if let Some(release) = self.0.take() {
            release();
        }
    }
}

impl fmt::Debug for Delay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = if self.0.is_some() { "waits" } else { "none" };
        write!(f, "Delay({name})")
    }
}

/// What [`SystemEvents`] tell.
#[derive(Debug)]
pub enum SystemNews {
    /// Something happens now. Several events can have the same cause: many
    /// desktops lock the screen before standby.
    Event(SystemEvent, Delay),
    /// Nobody will tell when this happens, or not in every case: the service
    /// for it is missing or has ended. The user should know it. Only the time
    /// without activity locks then.
    Unwatched(SystemEvent),
}

/// Waits for what the system announces. The program works without any of it.
///
/// Each call of `next` waits until there is news, so this belongs in a thread
/// of its own. It ends when nothing can come any more. What is watched ends
/// when this is dropped.
#[derive(Debug)]
pub struct SystemEvents(Receiver<SystemNews>);

impl Iterator for SystemEvents {
    type Item = SystemNews;

    fn next(&mut self) -> Option<SystemNews> {
        self.0.recv().ok()
    }
}

/// For tests, which send the news themselves.
impl From<Receiver<SystemNews>> for SystemEvents {
    fn from(news: Receiver<SystemNews>) -> Self {
        Self(news)
    }
}

/// Starts to watch the system. The connections are made in the background: the
/// first news say what cannot be watched here.
#[must_use]
pub fn system_events() -> SystemEvents {
    let (sender, receiver) = channel();
    #[cfg(target_os = "linux")]
    crate::linux::watch_system(&sender);
    #[cfg(windows)]
    crate::windows::watch_system(&sender);
    #[cfg(not(any(target_os = "linux", windows)))]
    for event in SystemEvent::ALL {
        // The receiver is still here.
        let _ = sender.send(SystemNews::Unwatched(event));
    }
    receiver.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    };

    #[test]
    fn a_delay_ends_once_and_only_when_it_is_dropped() {
        let released = Arc::new(AtomicU32::new(0));
        let count = Arc::clone(&released);
        let delay = Delay::new(move || {
            count.fetch_add(1, Ordering::Relaxed);
        });
        let (sender, receiver) = channel();
        let event = SystemEvent::GoingToSleep;
        sender.send(SystemNews::Event(event, delay)).unwrap();
        drop(sender);
        let mut news: Vec<_> = SystemEvents::from(receiver).collect();
        assert_eq!(released.load(Ordering::Relaxed), 0);
        let Some(SystemNews::Event(SystemEvent::GoingToSleep, delay)) = news.pop() else {
            panic!("the event");
        };
        drop(delay);
        assert_eq!(released.load(Ordering::Relaxed), 1);
        drop(Delay::default());
    }
}
