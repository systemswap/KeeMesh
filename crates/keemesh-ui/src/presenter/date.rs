//! Dates and times in the form of the selected language (I18N-14).

use keemesh_core::model::{CalendarTime, Time};

pub(crate) use crate::system::LocalTime;

/// The forms in which dates are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DateForm {
    /// `28.12.2026 09:30`
    German,
    /// `2026-12-28 09:30`: with English texts, because `12/11` means different
    /// days in different countries.
    International,
}

/// The date without the time.
pub(crate) fn day_text(time: Time, form: DateForm, local: &dyn LocalTime) -> String {
    let date = calendar(time, local);
    match form {
        DateForm::German => format!("{:02}.{:02}.{:04}", date.day, date.month, date.year),
        DateForm::International => format!("{:04}-{:02}-{:02}", date.year, date.month, date.day),
    }
}

/// The date and the time to the minute.
pub(crate) fn moment_text(time: Time, form: DateForm, local: &dyn LocalTime) -> String {
    let date = calendar(time, local);
    let day = day_text(time, form, local);
    format!("{day} {:02}:{:02}", date.hour, date.minute)
}

/// The date, with the time only if it is not midnight. For expiry, which is
/// mostly a day.
pub(crate) fn expiry_text(time: Time, form: DateForm, local: &dyn LocalTime) -> String {
    let date = calendar(time, local);
    if (date.hour, date.minute) == (0, 0) {
        day_text(time, form, local)
    } else {
        moment_text(time, form, local)
    }
}

/// Reads a date with an optional time. Both forms are understood in every
/// language. `None` if it is not a date.
pub(crate) fn parse(text: &str, local: &dyn LocalTime) -> Option<Time> {
    let mut words = text.split_whitespace();
    let (year, month, day) = parse_day(words.next()?)?;
    let (hour, minute) = words.next().map_or(Some((0, 0)), parse_clock)?;
    if words.next().is_some() {
        return None;
    }
    let time = Time::from_calendar(CalendarTime {
        year,
        month,
        day,
        hour,
        minute,
        second: 0,
    })?;
    to_utc(time, local)
}

/// The start of the day that is `months` months after `now`. If that month is
/// shorter, it is its last day.
pub(crate) fn day_in_months(now: Time, months: u32, local: &dyn LocalTime) -> Option<Time> {
    let today = calendar(now, local);
    let month = i64::from(today.month) - 1 + i64::from(months);
    let (year, month) = (today.year + month / 12, u8::try_from(month % 12 + 1).ok()?);
    let day = (1..=today.day).rev().find_map(|day| {
        Time::from_calendar(CalendarTime {
            year,
            month,
            day,
            hour: 0,
            minute: 0,
            second: 0,
        })
    })?;
    to_utc(day, local)
}

fn calendar(time: Time, local: &dyn LocalTime) -> CalendarTime {
    let offset = time.to_unix().map_or(0, |unix| local.offset_at(unix));
    Time::from_seconds(time.seconds().saturating_add(offset.into())).calendar()
}

fn to_utc(local_time: Time, local: &dyn LocalTime) -> Option<Time> {
    // The offset is known for a point in time and not for a local time. A
    // second look settles it, except in the hour in which the clocks change.
    let first = i64::from(local.offset_at(local_time.to_unix()?));
    let guess = local_time.to_unix()?.checked_sub(first)?;
    let offset = i64::from(local.offset_at(guess));
    Some(Time::from_seconds(
        local_time.seconds().checked_sub(offset)?,
    ))
}

fn parse_day(text: &str) -> Option<(i64, u8, u8)> {
    let (separator, is_year_first) = if text.contains('.') {
        ('.', false)
    } else {
        ('-', true)
    };
    let mut parts = text.split(separator);
    let (first, second, third) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let (year, day) = if is_year_first {
        (first, third)
    } else {
        (third, first)
    };
    // Two digits could mean two centuries.
    if year.len() != 4 {
        return None;
    }
    Some((
        number(year)?.into(),
        number(second)?.try_into().ok()?,
        number(day)?.try_into().ok()?,
    ))
}

fn parse_clock(text: &str) -> Option<(u8, u8)> {
    let (hour, minute) = text.split_once(':')?;
    Some((
        number(hour)?.try_into().ok()?,
        number(minute)?.try_into().ok()?,
    ))
}

/// A number of digits only: `parse` alone would also take a sign.
fn number(text: &str) -> Option<u16> {
    let is_number = text.bytes().all(|byte| byte.is_ascii_digit());
    is_number.then(|| text.parse().ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One hour ahead, two in the half year from 1 April 2026.
    struct Seasons;

    impl LocalTime for Seasons {
        fn offset_at(&self, unix: i64) -> i32 {
            let summer = 1_775_001_600..1_790_812_800;
            if summer.contains(&unix) { 7200 } else { 3600 }
        }
    }

    fn text(entered: &str, form: DateForm) -> Option<String> {
        parse(entered, &Seasons).map(|time| expiry_text(time, form, &Seasons))
    }

    #[test]
    fn a_date_comes_back_as_it_was_entered() {
        for entered in ["2026-12-28", "2026-07-01", "2026-07-01 13:45", "2028-02-29"] {
            assert_eq!(
                text(entered, DateForm::International).as_deref(),
                Some(entered)
            );
        }
        for entered in ["28.12.2026", "01.07.2026 08:05"] {
            assert_eq!(text(entered, DateForm::German).as_deref(), Some(entered));
        }
    }

    #[test]
    fn both_forms_are_understood_whatever_the_language() {
        assert_eq!(
            text("1.7.2026", DateForm::International).as_deref(),
            Some("2026-07-01")
        );
        assert_eq!(
            text(" 2026-7-1 ", DateForm::German).as_deref(),
            Some("01.07.2026")
        );
    }

    #[test]
    fn what_is_not_a_date_is_refused() {
        for entered in [
            "",
            "x",
            "2026-13-01",
            "2026-02-30",
            "29.02.2027",
            "26-01-01",
            "01.01.26",
            "2026-01-01 25:00",
            "2026-01-01 10",
            "2026-01-01 10:00 x",
            "2026-01-01-01",
            "+2026-01-01",
            "2026-01--1",
        ] {
            assert_eq!(text(entered, DateForm::International), None, "{entered}");
        }
    }

    #[test]
    fn months_from_today_end_on_a_day_that_exists() {
        let now = parse("2026-01-31 23:59", &Seasons).unwrap();
        let day = |months| {
            let time = day_in_months(now, months, &Seasons).unwrap();
            expiry_text(time, DateForm::International, &Seasons)
        };
        assert_eq!(day(0), "2026-01-31");
        assert_eq!(day(1), "2026-02-28");
        assert_eq!(day(6), "2026-07-31");
        assert_eq!(day(12), "2027-01-31");
        assert_eq!(day(25), "2028-02-29");
    }
}
