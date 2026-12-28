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
    SystemTime::now().into()
}

/// The time since the start of the computer, with the time that it has slept.
pub(crate) fn uptime() -> Duration {
    platform::Moment::now().since(platform::Moment::from_start(Duration::ZERO))
}

/// Waits, or returns early after a cancellation.
pub(crate) fn pause(duration: Duration, control: &(impl crypto::Control + ?Sized)) {
    let mut rest = duration;
    while !rest.is_zero() && !control.is_cancelled() {
        let slice = rest.min(SLICE);
        thread::sleep(slice);
        rest = rest.saturating_sub(slice);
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
    fn both_clocks_go_on() {
        let control = JobControl::default();
        let (now, uptime) = (control.now(), control.uptime());
        thread::sleep(Duration::from_millis(5));
        assert!(control.uptime() >= uptime + Duration::from_millis(5));
        assert!(control.now() > now);
    }
}
