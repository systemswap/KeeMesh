//! Times of the server.

use std::time::Duration;

use crate::target::Moment;

/// The time from 1601, where SMB begins, to 1970, in seconds.
const TO_1970: i64 = 11_644_473_600;

/// SMB counts in steps of a ten-millionth of a second.
const STEPS_PER_SECOND: u64 = 10_000_000;

/// After this time the clock of the server is not derived from what it has said
/// any more. The clock of the device can run at another speed, and somebody can
/// have set the one of the server.
const FRESH_FOR: Duration = Duration::from_secs(10 * 60);

/// Reads a time as SMB writes it. Zero means that the server does not know it,
/// and so does everything that is negative as a signed number.
pub(super) fn moment(time: u64) -> Option<Moment> {
    if time == 0 || time > i64::MAX.unsigned_abs() {
        return None;
    }
    let seconds = i64::try_from(time / STEPS_PER_SECOND).ok()?;
    let nanoseconds = u32::try_from(time % STEPS_PER_SECOND).ok()?;
    Moment::new(seconds.checked_sub(TO_1970)?, nanoseconds.checked_mul(100)?)
}

/// The clock of a server.
///
/// A server tells its time only once, at the beginning of a connection. From then
/// on the time goes on by the clock of this device. Before version 3.1.1 of the
/// protocol nothing protects this time on its way: somebody in between could make a
/// file look older than it is. A changed file has other attributes all the same.
#[derive(Debug, Clone, Copy)]
pub(super) struct Clock {
    /// What the server has said.
    time: u64,
    /// When this had arrived, by [`Control::uptime`].
    ///
    /// [`Control::uptime`]: crate::target::Control::uptime
    since: Duration,
}

impl Clock {
    /// `None` if the server does not tell its time.
    pub(super) fn new(time: u64, since: Duration) -> Option<Self> {
        moment(time).map(|_| Self { time, since })
    }

    /// Whether the time was told so long ago that it is not used any more.
    pub(super) fn is_outdated(&self, now: Duration) -> bool {
        now.saturating_sub(self.since) > FRESH_FOR
    }

    /// The time of the server at the moment `now` of this device, or `None` if it
    /// [is outdated](Clock::is_outdated).
    ///
    /// It is never later than the real one, but usually a little earlier: the time
    /// is the one at which the server began with its answer, and everything until
    /// the arrival of that answer is missing. Some servers also only know the time
    /// in steps of 16 milliseconds. So a file never looks older than it is, and
    /// nothing is taken for proven that is not (SYNC-10). A file that was written a
    /// moment ago can look as if it came from the future.
    pub(super) fn at(&self, now: Duration) -> Option<Moment> {
        let passed = now.checked_sub(self.since)?;
        if self.is_outdated(now) {
            return None;
        }
        let steps = u64::try_from(passed.as_nanos() / 100).ok()?;
        moment(self.time.checked_add(steps)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1970, in the steps of SMB.
    const START: u64 = 116_444_736_000_000_000;

    #[test]
    fn times() {
        for (time, seconds, nanoseconds) in [
            (START, 0, 0),
            (START + 1, 0, 100),
            (START + 9_999_999, 0, 999_999_900),
            (START + 10_000_000, 1, 0),
            (START - 1, -1, 999_999_900),
            // 2027-01-31 14:05:59.5 UTC.
            (START + 18_014_043_595_000_000, 1_801_404_359, 500_000_000),
            (1, -11_644_473_600, 100),
        ] {
            assert_eq!(moment(time), Moment::new(seconds, nanoseconds), "{time}");
        }
        assert!(moment(i64::MAX.unsigned_abs()).is_some());
        for time in [0, i64::MAX.unsigned_abs() + 1, u64::MAX] {
            assert_eq!(moment(time), None);
        }
    }

    #[test]
    fn the_clock_goes_on() {
        let seconds = Duration::from_secs;
        let clock = Clock::new(START, seconds(100)).unwrap();
        assert_eq!(clock.at(seconds(100)), Moment::new(0, 0));
        let later = seconds(107) + Duration::from_nanos(1_234_567);
        assert_eq!(clock.at(later), Moment::new(7, 1_234_500));
        assert_eq!(clock.at(seconds(700)), Moment::new(600, 0));
        // Nobody knows it any more, or something is wrong with the clock here.
        assert_eq!(clock.at(seconds(701)), None);
        assert_eq!(clock.at(seconds(99)), None);
        for (now, expected) in [(99, false), (100, false), (700, false), (701, true)] {
            assert_eq!(clock.is_outdated(seconds(now)), expected);
        }
        assert!(Clock::new(0, seconds(100)).is_none());
        let end = Clock::new(i64::MAX.unsigned_abs(), seconds(0)).unwrap();
        assert_eq!(end.at(seconds(1)), None);
    }
}
