//! Points in time as KDBX stores them.

use std::time::{SystemTime, UNIX_EPOCH};

const SECONDS_PER_DAY: i64 = 86_400;
/// Seconds from the start of the year 1 to the start of the year 1970.
const UNIX_EPOCH_SECONDS: i64 = 719_162 * SECONDS_PER_DAY;

/// Days of the cycles after which the Gregorian calendar repeats itself.
const DAYS_400_YEARS: i64 = 146_097;
const DAYS_100_YEARS: i64 = 36_524;
const DAYS_4_YEARS: i64 = 1_461;
const DAYS_YEAR: i64 = 365;

/// Days before the first of each month in a year that starts in March, so
/// that the leap day is the last day of the year.
const DAYS_BEFORE_MONTH_FROM_MARCH: [i64; 12] =
    [0, 31, 61, 92, 122, 153, 184, 214, 245, 275, 306, 337];

/// Days from the first of January to the first of March in a common year.
const DAYS_JANUARY_FEBRUARY: i64 = 59;

/// A point in time: whole seconds since the start of the year 1 in UTC, as
/// the format stores it (KDBX-09).
///
/// Every number is a valid time. Years before the first one and years with
/// many digits make no sense in a database, but a file may contain them, and
/// they are kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Time(i64);

/// A point in time in UTC, taken apart by the Gregorian calendar.
///
/// The calendar is continued to all times. The year before the year 1 has the
/// number 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CalendarTime {
    /// The year.
    pub year: i64,
    /// The month from 1 to 12.
    pub month: u8,
    /// The day of the month, from 1.
    pub day: u8,
    /// The hour from 0 to 23.
    pub hour: u8,
    /// The minute from 0 to 59.
    pub minute: u8,
    /// The second from 0 to 59. The format knows no leap seconds.
    pub second: u8,
}

impl Time {
    /// The time with this number of seconds since the start of the year 1.
    #[must_use]
    pub const fn from_seconds(seconds: i64) -> Self {
        Self(seconds)
    }

    /// Seconds since the start of the year 1.
    #[must_use]
    pub const fn seconds(self) -> i64 {
        self.0
    }

    /// The time with this number of seconds since the start of 1970, or
    /// `None` if it does not fit.
    #[must_use]
    pub fn from_unix(seconds: i64) -> Option<Self> {
        seconds.checked_add(UNIX_EPOCH_SECONDS).map(Self)
    }

    /// Seconds since the start of 1970, or `None` if the number does not fit.
    #[must_use]
    pub fn to_unix(self) -> Option<i64> {
        self.0.checked_sub(UNIX_EPOCH_SECONDS)
    }

    /// The current time of the system, without fractions of a second.
    #[must_use]
    pub fn now() -> Self {
        let since_1970 = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_secs());
        let seconds = i64::try_from(since_1970).unwrap_or(i64::MAX);
        Self(seconds.saturating_add(UNIX_EPOCH_SECONDS))
    }

    /// The date and the time of day.
    #[must_use]
    pub fn calendar(self) -> CalendarTime {
        let days = self.0.div_euclid(SECONDS_PER_DAY);
        let of_day = self.0.rem_euclid(SECONDS_PER_DAY);
        let (year, month, day) = date(days);
        CalendarTime {
            year,
            month,
            day,
            hour: small(of_day / 3600),
            minute: small(of_day / 60 % 60),
            second: small(of_day % 60),
        }
    }

    /// The time at this date, or `None` if there is no such date or the
    /// number of seconds does not fit.
    #[must_use]
    pub fn from_calendar(time: CalendarTime) -> Option<Self> {
        let days = days_before(time.year, time.month, time.day)?;
        if time.hour > 23 || time.minute > 59 || time.second > 59 {
            return None;
        }
        let of_day =
            i64::from(time.hour) * 3600 + i64::from(time.minute) * 60 + i64::from(time.second);
        // The first day of all begins before the smallest number of seconds
        // and ends behind it, so the sum has to be computed in more bits.
        let seconds = i128::from(days) * i128::from(SECONDS_PER_DAY) + i128::from(of_day);
        i64::try_from(seconds).ok().map(Self)
    }

    /// Reads a time such as `2024-02-29T12:30:01Z`, the form that KDBX 3.1
    /// and exports use.
    ///
    /// Fractions of a second are dropped, a distance to UTC is taken into
    /// account. A time without any note about its zone is one in UTC, because
    /// the format stores nothing else. Returns `None` for everything that is
    /// no time.
    #[must_use]
    pub fn parse_iso(text: &str) -> Option<Self> {
        let text = text.trim_matches(|c: char| c.is_ascii_whitespace());
        let (date, rest) = text.split_once('T')?;
        let mut date = date.split('-');
        let year = date.next()?;
        // Four digits at least; 18 digits always fit and are far more than
        // the seconds can express.
        if !(4..=18).contains(&year.len()) {
            return None;
        }
        let year = digits(year)?;
        let month = two_digits(date.next()?)?;
        let day = two_digits(date.next()?)?;
        if date.next().is_some() || year < 1 {
            return None;
        }

        let zone_at = rest
            .find(|c: char| !matches!(c, '0'..='9' | ':' | '.'))
            .unwrap_or(rest.len());
        let (time, zone) = rest.split_at_checked(zone_at)?;
        let offset = zone_offset(zone)?;
        let time = match time.split_once('.') {
            Some((time, fraction)) => {
                digits(fraction)?;
                time
            }
            None => time,
        };
        let mut time = time.split(':');
        let hour = two_digits(time.next()?)?;
        let minute = two_digits(time.next()?)?;
        let second = two_digits(time.next()?)?;
        if time.next().is_some() {
            return None;
        }
        let local = Self::from_calendar(CalendarTime {
            year,
            month,
            day,
            hour,
            minute,
            second,
        })?;
        local.0.checked_sub(offset).map(Self)
    }
}

/// A number that is known to be small. The bound is there because the
/// compiler does not know it.
fn small(number: i64) -> u8 {
    u8::try_from(number).unwrap_or(u8::MAX)
}

fn digits(text: &str) -> Option<i64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    // A fraction can have any number of digits. Only whether they are digits
    // matters there.
    Some(text.parse().unwrap_or(i64::MAX))
}

fn two_digits(text: &str) -> Option<u8> {
    (text.len() == 2).then(|| digits(text).map(small)).flatten()
}

/// Seconds to subtract for `Z`, nothing, or a distance such as `+01:00`.
fn zone_offset(zone: &str) -> Option<i64> {
    if zone.is_empty() || zone == "Z" {
        return Some(0);
    }
    let (sign, distance) = match zone.split_at_checked(1)? {
        ("+", distance) => (1, distance),
        ("-", distance) => (-1, distance),
        _ => return None,
    };
    let (hours, minutes) = distance.split_once(':')?;
    let (hours, minutes) = (two_digits(hours)?, two_digits(minutes)?);
    if hours > 14 || minutes > 59 {
        return None;
    }
    Some(sign * (i64::from(hours) * 3600 + i64::from(minutes) * 60))
}

fn is_leap_year(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

fn days_in_month(year: i64, month: u8) -> Option<u8> {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => Some(31),
        4 | 6 | 9 | 11 => Some(30),
        2 if is_leap_year(year) => Some(29),
        2 => Some(28),
        _ => None,
    }
}

/// Days from the first of January of the year 1 to this date, or `None` if
/// there is no such date or the number cannot be a number of seconds.
fn days_before(year: i64, month: u8, day: u8) -> Option<i64> {
    if day < 1 || day > days_in_month(year, month)? {
        return None;
    }
    // January and February belong to the year that began in the March before.
    let (year, month_from_march) = if month > 2 {
        (year, month.checked_sub(3)?)
    } else {
        (year.checked_sub(1)?, month.checked_add(9)?)
    };
    let before_month = DAYS_BEFORE_MONTH_FROM_MARCH.get(usize::from(month_from_march))?;
    let leap_days = year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
    year.checked_mul(DAYS_YEAR)?
        .checked_add(leap_days)?
        // From the first of March of the year 0 to the start of the year 1.
        .checked_sub(DAYS_YEAR - DAYS_JANUARY_FEBRUARY)?
        .checked_add(before_month + i64::from(day) - 1)
}

/// The date of a day, counted from the first of January of the year 1.
///
/// The number of days is that of a 64 bit number of seconds, so the sums stay
/// far away from the ends of the range.
fn date(days: i64) -> (i64, u8, u8) {
    let days = days + (DAYS_YEAR - DAYS_JANUARY_FEBRUARY);
    let cycles_400 = days.div_euclid(DAYS_400_YEARS);
    let mut rest = days.rem_euclid(DAYS_400_YEARS);
    // The last of four centuries and the last of four years are a day longer.
    // The bounds put that day where it belongs.
    let centuries = (rest / DAYS_100_YEARS).min(3);
    rest -= centuries * DAYS_100_YEARS;
    let cycles_4 = rest / DAYS_4_YEARS;
    rest -= cycles_4 * DAYS_4_YEARS;
    let years = (rest / DAYS_YEAR).min(3);
    rest -= years * DAYS_YEAR;

    let year = cycles_400 * 400 + centuries * 100 + cycles_4 * 4 + years;
    let mut month_from_march = 0;
    let mut before_month = 0;
    for (index, before) in (0u8..).zip(DAYS_BEFORE_MONTH_FROM_MARCH) {
        if before <= rest {
            month_from_march = index;
            before_month = before;
        }
    }
    let day = small(rest - before_month + 1);
    if month_from_march < 10 {
        (year, month_from_march + 3, day)
    } else {
        (year + 1, month_from_march - 9, day)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(year: i64, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> CalendarTime {
        CalendarTime {
            year,
            month,
            day,
            hour,
            minute,
            second,
        }
    }

    #[test]
    fn known_times() {
        for (seconds, time) in [
            (0, at(1, 1, 1, 0, 0, 0)),
            (-1, at(0, 12, 31, 23, 59, 59)),
            (UNIX_EPOCH_SECONDS, at(1970, 1, 1, 0, 0, 0)),
            // The first second of 2000 is 946,684,800 in Unix time.
            (UNIX_EPOCH_SECONDS + 946_684_800, at(2000, 1, 1, 0, 0, 0)),
            // 1,709,209,801 is 2024-02-29 12:30:01.
            (
                UNIX_EPOCH_SECONDS + 1_709_209_801,
                at(2024, 2, 29, 12, 30, 1),
            ),
            // The last second that the original can express.
            (315_537_897_599, at(9999, 12, 31, 23, 59, 59)),
        ] {
            let found = Time::from_seconds(seconds);
            assert_eq!(found.calendar(), time);
            assert_eq!(Time::from_calendar(time), Some(found));
        }
    }

    /// Every day of 1,200 years around the year 1 follows the one before it.
    #[test]
    fn days_follow_each_other() {
        let mut previous = Time::from_seconds(-300_000 * SECONDS_PER_DAY).calendar();
        for day in -299_999..150_000 {
            let time = Time::from_seconds(day * SECONDS_PER_DAY);
            let found = time.calendar();
            let expected = if previous.day < days_in_month(previous.year, previous.month).unwrap() {
                (previous.year, previous.month, previous.day + 1)
            } else if previous.month < 12 {
                (previous.year, previous.month + 1, 1)
            } else {
                (previous.year + 1, 1, 1)
            };
            assert_eq!((found.year, found.month, found.day), expected);
            assert_eq!(Time::from_calendar(found), Some(time));
            previous = found;
        }
    }

    #[test]
    fn every_number_of_seconds_is_a_time() {
        let mut numbers = vec![i64::MIN, i64::MAX, 0];
        for shift in 0..63 {
            for offset in [-1, 0, 1] {
                numbers.push((1 << shift) + offset);
                numbers.push(-(1 << shift) + offset);
            }
        }
        for near in 0..200_000 {
            numbers.push(i64::MIN + near);
            numbers.push(i64::MAX - near);
        }
        for seconds in numbers {
            let time = Time::from_seconds(seconds);
            assert_eq!(
                Time::from_calendar(time.calendar()),
                Some(time),
                "{seconds}"
            );
        }
        let first = Time::from_seconds(i64::MIN).calendar();
        let mut before = first;
        before.second = first.second.checked_sub(1).unwrap();
        assert_eq!(Time::from_calendar(before), None);
        assert_eq!(Time::from_calendar(at(i64::MAX, 1, 1, 0, 0, 0)), None);
        assert_eq!(Time::from_calendar(at(i64::MIN, 1, 1, 0, 0, 0)), None);
    }

    #[test]
    fn dates_that_do_not_exist() {
        for time in [
            at(2023, 2, 29, 0, 0, 0),
            at(1900, 2, 29, 0, 0, 0),
            at(2024, 0, 1, 0, 0, 0),
            at(2024, 13, 1, 0, 0, 0),
            at(2024, 1, 0, 0, 0, 0),
            at(2024, 4, 31, 0, 0, 0),
            at(2024, 1, 1, 24, 0, 0),
            at(2024, 1, 1, 0, 60, 0),
            at(2024, 1, 1, 0, 0, 60),
        ] {
            assert_eq!(Time::from_calendar(time), None, "{time:?}");
        }
        assert!(Time::from_calendar(at(2000, 2, 29, 0, 0, 0)).is_some());
    }

    #[test]
    fn unix_time() {
        assert_eq!(Time::from_unix(0), Some(Time(UNIX_EPOCH_SECONDS)));
        assert_eq!(Time(UNIX_EPOCH_SECONDS + 5).to_unix(), Some(5));
        assert_eq!(Time::from_unix(i64::MAX), None);
        assert_eq!(Time(i64::MIN).to_unix(), None);
        let now = Time::now().calendar();
        assert!((2024..3000).contains(&now.year));
    }

    #[test]
    fn iso_times() {
        let expected = Time::from_calendar(at(2024, 2, 29, 12, 30, 1));
        for text in [
            "2024-02-29T12:30:01Z",
            " \r\n2024-02-29T12:30:01Z\t",
            "2024-02-29T12:30:01",
            "2024-02-29T12:30:01.999Z",
            "2024-02-29T12:30:01.99999999999999999999999999Z",
            "2024-02-29T13:30:01+01:00",
            "2024-02-29T07:00:01-05:30",
            "2024-03-01T02:30:01+14:00",
        ] {
            assert_eq!(Time::parse_iso(text), expected, "{text}");
        }
        let first = Time::parse_iso("0001-01-01T00:00:00Z");
        assert_eq!(first, Some(Time::from_seconds(0)));
        let large = Time::parse_iso("12024-01-01T00:00:00Z").unwrap();
        assert_eq!(large.calendar().year, 12_024);
    }

    #[test]
    fn texts_that_are_no_iso_time() {
        for text in [
            "",
            "T",
            "now",
            "2024-02-29",
            "2024-02-30T00:00:00Z",
            "2024-02-29 12:30:01Z",
            "2024-02-29T12:30Z",
            "2024-02-29T12:30:01:00Z",
            "2024-02-29T12:30:01.Z",
            "2024-02-29T12:30:01.1.1Z",
            "2024-02-29T12:30:01z",
            "2024-02-29T12:30:01ZZ",
            "2024-02-29T12:30:01+1:00",
            "2024-02-29T12:30:01+15:00",
            "2024-02-29T12:30:01+01",
            "2024-2-29T12:30:01Z",
            "24-02-29T12:30:01Z",
            "0000-01-01T00:00:00Z",
            "-2024-02-29T12:30:01Z",
            "+2024-02-29T12:30:01Z",
            "999999999999999999-01-01T00:00:00Z",
            "9999999999999999999-01-01T00:00:00Z",
            "2024-02-29T12:30:01€",
            "２０２４-02-29T12:30:01Z",
        ] {
            assert_eq!(Time::parse_iso(text), None, "{text}");
        }
    }
}
