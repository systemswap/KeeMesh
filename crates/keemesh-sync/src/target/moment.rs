//! Points in time with fractions of a second.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

const NANOSECONDS: u32 = 1_000_000_000;

/// A point in time as seconds since the start of 1970 in UTC, and nanoseconds.
///
/// Times of files are compared exactly, so every step of the clock of a file
/// system has to fit in. The time of the KDBX format has whole seconds only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Moment {
    seconds: i64,
    nanoseconds: u32,
}

impl Moment {
    /// The time with these seconds and the nanoseconds after them, or `None` if
    /// they are a second or more.
    #[must_use]
    pub const fn new(seconds: i64, nanoseconds: u32) -> Option<Self> {
        if nanoseconds < NANOSECONDS {
            Some(Self {
                seconds,
                nanoseconds,
            })
        } else {
            None
        }
    }

    /// The time at the start of this second.
    #[must_use]
    pub const fn from_seconds(seconds: i64) -> Self {
        Self {
            seconds,
            nanoseconds: 0,
        }
    }

    /// Whole seconds since the start of 1970, rounded down.
    #[must_use]
    pub const fn seconds(self) -> i64 {
        self.seconds
    }

    /// The nanoseconds after [`Moment::seconds`].
    #[must_use]
    pub const fn nanoseconds(self) -> u32 {
        self.nanoseconds
    }

    /// The time that has passed since `earlier`, or `None` if that is later.
    #[must_use]
    pub fn since(self, earlier: Self) -> Option<Duration> {
        if self < earlier {
            return None;
        }
        // The distance of two numbers with 64 bits fits into 64 bits without a
        // sign.
        let mut seconds = self.seconds.abs_diff(earlier.seconds);
        let mut nanoseconds = self.nanoseconds;
        if nanoseconds < earlier.nanoseconds {
            // The seconds differ then, because this one is not earlier.
            seconds = seconds.saturating_sub(1);
            nanoseconds = nanoseconds.saturating_add(NANOSECONDS);
        }
        let nanoseconds = nanoseconds.saturating_sub(earlier.nanoseconds);
        Some(Duration::new(seconds, nanoseconds))
    }

    /// The time between both, whichever is the earlier one.
    #[must_use]
    pub fn distance(self, other: Self) -> Duration {
        let (earlier, later) = (self.min(other), self.max(other));
        later.since(earlier).unwrap_or_default()
    }
}

impl From<SystemTime> for Moment {
    fn from(time: SystemTime) -> Self {
        // Beyond the range there is no time of a file that makes sense.
        let whole = |duration: Duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX);
        match time.duration_since(UNIX_EPOCH) {
            Ok(since) => Self {
                seconds: whole(since),
                nanoseconds: since.subsec_nanos(),
            },
            Err(error) => {
                let before = error.duration();
                let (seconds, nanoseconds) = (-whole(before), before.subsec_nanos());
                if nanoseconds == 0 {
                    return Self::from_seconds(seconds);
                }
                Self {
                    seconds: seconds.saturating_sub(1),
                    nanoseconds: NANOSECONDS - nanoseconds,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moment(seconds: i64, nanoseconds: u32) -> Moment {
        Moment::new(seconds, nanoseconds).unwrap()
    }

    #[test]
    fn nanoseconds_are_less_than_a_second() {
        assert_eq!(Moment::new(1, NANOSECONDS), None);
        let last = moment(1, NANOSECONDS - 1);
        assert_eq!((last.seconds(), last.nanoseconds()), (1, NANOSECONDS - 1));
        assert!(last < Moment::from_seconds(2));
    }

    #[test]
    fn the_time_between_two_moments() {
        for (later, earlier, expected) in [
            (moment(5, 0), moment(5, 0), Duration::ZERO),
            (moment(5, 7), moment(5, 3), Duration::from_nanos(4)),
            (
                moment(6, 0),
                moment(5, 1),
                Duration::from_nanos(999_999_999),
            ),
            (
                moment(2, 5),
                moment(-3, 6),
                Duration::new(4, NANOSECONDS - 1),
            ),
            (
                moment(i64::MAX, 1),
                moment(i64::MIN, 0),
                Duration::new(u64::MAX, 1),
            ),
        ] {
            assert_eq!(later.since(earlier), Some(expected));
            assert_eq!(later.distance(earlier), expected);
            assert_eq!(earlier.distance(later), expected);
            if later != earlier {
                assert_eq!(earlier.since(later), None);
            }
        }
    }

    #[test]
    fn times_of_the_system() {
        let after = UNIX_EPOCH + Duration::new(3, 500);
        assert_eq!(Moment::from(after), moment(3, 500));
        let before = UNIX_EPOCH - Duration::new(3, 500);
        assert_eq!(Moment::from(before), moment(-4, NANOSECONDS - 500));
        let before = UNIX_EPOCH - Duration::from_secs(3);
        assert_eq!(Moment::from(before), moment(-3, 0));
        assert_eq!(Moment::from(UNIX_EPOCH), moment(0, 0));
    }
}
