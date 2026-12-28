//! Locking after a time without activity (SEC-01).

use std::time::Duration;

use keemesh_platform::Moment;

/// Knows when the time without activity is over. One for all databases.
///
/// It has no clock of its own: whoever calls it gives the time. The user
/// interface reports every key and every movement of the mouse, and asks about
/// once a second.
#[derive(Debug, Clone)]
pub struct AutoLock {
    period: Option<Duration>,
    last: Moment,
}

impl AutoLock {
    /// Starts to count. `None` never locks. The minutes come from
    /// [`crate::config::Settings::lock_after_minutes`].
    #[must_use]
    pub fn new(minutes: Option<u32>, now: Moment) -> Self {
        Self {
            period: period(minutes),
            last: now,
        }
    }

    /// Changes the time. What has passed since the last activity counts.
    pub fn set_minutes(&mut self, minutes: Option<u32>) {
        self.period = period(minutes);
    }

    /// The user does something.
    ///
    /// This does not help any more when the time is over: whoever wakes up a
    /// computer moves the mouse first, and that can be somebody else.
    pub fn activity(&mut self, now: Moment) {
        if !self.is_due(now) {
            self.last = now;
        }
    }

    /// Starts to count again, because the user has unlocked a database.
    pub fn restart(&mut self, now: Moment) {
        self.last = now;
    }

    /// Whether everything has to be locked. It stays so until
    /// [`AutoLock::restart`].
    #[must_use]
    pub fn is_due(&self, now: Moment) -> bool {
        self.remaining(now) == Some(Duration::ZERO)
    }

    /// The time until then if the user does nothing. `None`: never.
    #[must_use]
    pub fn remaining(&self, now: Moment) -> Option<Duration> {
        let period = self.period?;
        Some(period.saturating_sub(now.since(self.last)))
    }
}

fn period(minutes: Option<u32>) -> Option<Duration> {
    Some(Duration::from_secs(u64::from(minutes?) * 60))
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn at(seconds: u64) -> Moment {
        Moment::from_start(Duration::from_secs(seconds))
    }

    const fn seconds(seconds: u64) -> Option<Duration> {
        Some(Duration::from_secs(seconds))
    }

    #[test]
    fn activity_puts_the_lock_off() {
        let mut lock = AutoLock::new(Some(2), at(1000));
        assert_eq!(lock.remaining(at(1000)), seconds(120));
        assert!(!lock.is_due(at(1119)));
        assert!(lock.is_due(at(1120)));
        lock.activity(at(1119));
        assert_eq!(lock.remaining(at(1120)), seconds(119));
        assert!(!lock.is_due(at(1238)));
        assert!(lock.is_due(at(1239)));
    }

    /// The first thing that happens after a night in standby is a movement of
    /// the mouse, before anybody has asked whether the time is over.
    #[test]
    fn activity_after_the_time_does_not_unlock() {
        let mut lock = AutoLock::new(Some(5), at(0));
        lock.activity(at(8 * 3600));
        assert!(lock.is_due(at(8 * 3600)));
        lock.activity(at(8 * 3600 + 1));
        assert!(lock.is_due(at(8 * 3600 + 1)));
        lock.restart(at(9 * 3600));
        assert_eq!(lock.remaining(at(9 * 3600)), seconds(300));
    }

    #[test]
    fn never_is_never() {
        let mut lock = AutoLock::new(None, at(0));
        assert_eq!(lock.remaining(at(1 << 40)), None);
        assert!(!lock.is_due(at(1 << 40)));
        // The activity counts also in this time.
        lock.activity(at(1000));
        lock.set_minutes(Some(1));
        assert_eq!(lock.remaining(at(1010)), seconds(50));
        lock.set_minutes(None);
        assert_eq!(lock.remaining(at(1010)), None);
    }

    #[test]
    fn a_shorter_time_counts_at_once() {
        let mut lock = AutoLock::new(Some(120), at(0));
        assert!(!lock.is_due(at(600)));
        lock.set_minutes(Some(10));
        assert!(lock.is_due(at(600)));
    }
}
