//! The clock and the breaks of a sync.

use std::{
    thread,
    time::{Duration, SystemTime},
};

use keemesh_core::crypto;
use keemesh_platform as platform;
use keemesh_sync::target::{Control, Moment};

use crate::JobControl;

/// How long a break takes at least until a cancellation is noticed.
const SLICE: Duration = Duration::from_millis(50);

impl Control for JobControl {
    fn now(&self) -> Moment {
        now()
    }

    fn uptime(&self) -> Duration {
        uptime()
    }

    fn pause(&self, duration: Duration) {
        pause(duration, self);
    }
}

/// The time of this device.
pub(crate) fn now() -> Moment {
    let now = SystemTime::now();
    #[cfg(test)]
    let now = now + breaks::skipped();
    now.into()
}

/// The time since the start of the computer, with the time that it has slept.
pub(crate) fn uptime() -> Duration {
    let uptime = platform::Moment::now().since(platform::Moment::from_start(Duration::ZERO));
    #[cfg(test)]
    let uptime = uptime + breaks::skipped();
    uptime
}

/// Waits, or returns early after a cancellation.
pub(crate) fn pause(duration: Duration, control: &(impl crypto::Control + ?Sized)) {
    #[cfg(test)]
    if breaks::skip(duration) {
        return;
    }
    let mut rest = duration;
    while !rest.is_zero() && !control.is_cancelled() {
        let slice = rest.min(SLICE);
        thread::sleep(slice);
        rest = rest.saturating_sub(slice);
    }
}

/// A clock for tests that jumps over the breaks. Without it a test would spend
/// its time waiting until a file is old enough to be compared by its time.
#[cfg(test)]
pub(crate) mod breaks {
    use std::{
        cell::RefCell,
        sync::{Arc, Mutex},
        time::Duration,
    };

    /// How far the clock is ahead. All devices of a test share one.
    pub(crate) type Skipped = Arc<Mutex<Duration>>;

    thread_local! {
        static CLOCK: RefCell<Option<Skipped>> = const { RefCell::new(None) };
    }

    /// The clock of this thread, to be passed on to another one.
    pub(crate) fn clock() -> Option<Skipped> {
        CLOCK.with_borrow(Clone::clone)
    }

    /// Gives this thread a clock. `None` is the real one.
    pub(crate) fn set_clock(clock: Option<Skipped>) {
        CLOCK.set(clock);
    }

    pub(super) fn skipped() -> Duration {
        clock().map_or(Duration::ZERO, |clock| *clock.lock().unwrap())
    }

    /// Jumps, or returns `false` if the clock is the real one.
    pub(super) fn skip(duration: Duration) -> bool {
        let clock = clock();
        if let Some(clock) = &clock {
            *clock.lock().unwrap() += duration;
        }
        clock.is_some()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    #[test]
    fn a_break_ends_with_the_job() {
        let control = JobControl::default();
        let start = Instant::now();
        control.pause(Duration::from_millis(120));
        assert!(start.elapsed() >= Duration::from_millis(120));
        control.cancel();
        // Would take longer than any test.
        control.pause(Duration::from_secs(100_000));
    }

    #[test]
    fn a_clock_can_jump_over_a_break() {
        let control = JobControl::default();
        breaks::set_clock(Some(breaks::Skipped::default()));
        let (now, uptime) = (control.now(), control.uptime());
        let long = Duration::from_secs(100_000);
        control.pause(long);
        assert!(control.now().since(now).unwrap() >= long);
        assert!(control.uptime() >= uptime + long);
        breaks::set_clock(None);
        assert!(control.now().distance(now) < long);
    }

    #[test]
    fn both_clocks_go_on() {
        let control = JobControl::default();
        let (now, uptime) = (control.now(), control.uptime());
        // Under Windows the uptime goes on in steps of up to 16 milliseconds.
        thread::sleep(Duration::from_millis(50));
        assert!(control.uptime() >= uptime + Duration::from_millis(30));
        assert!(control.now() > now);
    }
}
