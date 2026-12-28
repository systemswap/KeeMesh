//! Points in time as HTTP writes them.

use keemesh_core::model::{CalendarTime, Time};

use crate::target::Moment;

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Reads a time in one of the three forms that HTTP allows (RFC 9110, section
/// 5.6.7). `None` for everything else.
///
/// The day of the week is not checked: nothing depends on it, and servers have
/// been seen that translate it.
pub(super) fn parse(text: &str) -> Option<Moment> {
    let words: Vec<&str> = text.split_ascii_whitespace().take(7).collect();
    let (day, month, year, time) = match words.as_slice() {
        // Sun, 31 Jan 2027 14:05:59 GMT
        [_, day, month, year, time, "GMT" | "UTC"] => (*day, *month, full_year(year)?, *time),
        // Sunday, 31-Jan-27 14:05:59 GMT
        [_, date, time, "GMT" | "UTC"] => {
            let mut parts = date.split('-');
            let (day, month, year) = (parts.next()?, parts.next()?, parts.next()?);
            if parts.next().is_some() {
                return None;
            }
            (day, month, short_year(year)?, *time)
        }
        // Sun Jan 31 14:05:59 2027
        [_, month, day, time, year] => (*day, *month, full_year(year)?, *time),
        _ => return None,
    };
    let month = MONTHS.iter().position(|name| *name == month)?;
    let mut parts = time.split(':');
    let (hour, minute, second) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let time = Time::from_calendar(CalendarTime {
        year,
        month: u8::try_from(month).ok()?.checked_add(1)?,
        day: number(day, 1..=2)?,
        hour: number(hour, 2..=2)?,
        minute: number(minute, 2..=2)?,
        // A leap second has no number of its own.
        second: number::<u8>(second, 2..=2)?.min(59),
    });
    time?.to_unix().map(Moment::from_seconds)
}

fn number<T: core::str::FromStr>(
    text: &str,
    digits: core::ops::RangeInclusive<usize>,
) -> Option<T> {
    let is_number = digits.contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit());
    is_number.then(|| text.parse().ok())?
}

fn full_year(text: &str) -> Option<i64> {
    number(text, 4..=4)
}

/// A year with two digits. This form is older than most servers, so it is never
/// far in the future.
fn short_year(text: &str) -> Option<i64> {
    let year: i64 = number(text, 2..=2)?;
    Some(if year < 70 { 2000 + year } else { 1900 + year })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_form_that_is_allowed() {
        let expected = Some(Moment::from_seconds(1_801_404_359));
        for text in [
            "Sun, 31 Jan 2027 14:05:59 GMT",
            "  Sun,  31 Jan 2027 14:05:59 GMT ",
            "So, 31 Jan 2027 14:05:59 GMT",
            "Sun, 31 Jan 2027 14:05:59 UTC",
            "Sun, 31 Jan 2027 14:05:60 GMT",
            "Sunday, 31-Jan-27 14:05:59 GMT",
            "Sun Jan 31 14:05:59 2027",
        ] {
            assert_eq!(parse(text), expected, "{text}");
        }
        for (text, seconds) in [
            ("Thu, 01 Jan 1970 00:00:00 GMT", 0),
            ("Thu, 1 Jan 1970 00:00:01 GMT", 1),
            ("Thu Jan  1 00:00:02 1970", 2),
            ("Thursday, 01-Jan-70 00:00:03 GMT", 3),
            ("Thu, 29 Feb 2024 23:59:59 GMT", 1_709_251_199),
            ("Wed, 31 Dec 1969 23:59:59 GMT", -1),
        ] {
            let moment = Moment::from_seconds(seconds);
            assert_eq!(parse(text), Some(moment), "{text}");
        }
    }

    #[test]
    fn everything_else_is_no_time() {
        for text in [
            "",
            "now",
            "0",
            "Sun, 31 Jan 2027 14:05:59",
            "Sun, 31 Jan 2027 14:05:59 +0100",
            "Sun, 31 Jan 2027 14:05:59 CET",
            "Sun, 31 Jan 27 14:05:59 GMT",
            "Sun, 31 jan 2027 14:05:59 GMT",
            "Sun, 31 Jän 2027 14:05:59 GMT",
            "Sun, 32 Jan 2027 14:05:59 GMT",
            "Sun, 00 Jan 2027 14:05:59 GMT",
            "Sun, 29 Feb 2027 14:05:59 GMT",
            "Sun, 31 Jan 2027 24:05:59 GMT",
            "Sun, 31 Jan 2027 14:60:59 GMT",
            "Sun, 31 Jan 2027 14:05 GMT",
            "Sun, 31 Jan 2027 14:05:59:00 GMT",
            "Sun, +1 Jan 2027 14:05:59 GMT",
            "Sun, 31 Jan 99999 14:05:59 GMT",
            "Sun, 31 Jan 2027 14:05:59 GMT GMT",
            "Sun Jan 31 14:05:59 2027 GMT",
            "Sunday, 31-Jan-2027 14:05:59 GMT",
            "Sunday, 31-Jan-27-1 14:05:59 GMT",
            "2027-01-31T14:05:59Z",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }
}
