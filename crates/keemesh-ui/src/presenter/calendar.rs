//! The days of a month for choosing one of them (UI-50b).

use keemesh_core::model::{CalendarTime, Time};

use super::date::DateForm;

const SECONDS_PER_DAY: i64 = 24 * 60 * 60;

const MONTHS_PER_YEAR: i64 = 12;

/// Rows of the calendar. A month touches up to six weeks, and with always the
/// same number nothing moves from one month to the next.
const WEEKS: usize = 6;

const DAYS_PER_WEEK: usize = 7;

/// The number of days that the calendar shows.
pub(crate) const CELLS: usize = WEEKS * DAYS_PER_WEEK;

/// A day without a time and without a time zone: the number of days since the
/// first one of the year 1, which was a Monday.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Day(i64);

impl Day {
    /// The first day that can be chosen. The one before it begins, east of
    /// Greenwich, before the first moment that a file can hold.
    pub(crate) const FIRST: Self = Self(1);

    /// The last day that can be chosen, 30 December 9999. The one after it
    /// can be too late west of Greenwich.
    pub(crate) const LAST: Self = Self(3_652_057);

    /// The day of a date. `None` if there is no such date or if it cannot be
    /// chosen.
    pub(crate) fn of(date: CalendarTime) -> Option<Self> {
        let day = Self(
            Time::from_calendar(date)?
                .seconds()
                .div_euclid(SECONDS_PER_DAY),
        );
        (Self::FIRST..=Self::LAST).contains(&day).then_some(day)
    }

    /// The date with midnight as the time.
    pub(crate) fn date(self) -> CalendarTime {
        Time::from_seconds(self.0.saturating_mul(SECONDS_PER_DAY)).calendar()
    }

    pub(crate) fn month(self) -> Month {
        let date = self.date();
        Month::of(date.year, date.month)
    }

    /// The day so many days later, or the last one that can be chosen.
    pub(crate) fn plus_days(self, days: i64) -> Self {
        self.0
            .checked_add(days)
            .map_or(self, Self)
            .clamp(Self::FIRST, Self::LAST)
    }

    /// The same day so many months later. If that month is shorter, it is its
    /// last day.
    pub(crate) fn plus_months(self, months: i64) -> Self {
        let month = self.month().plus(months);
        let day = i64::from(self.date().day) - 1;
        Self(month.start() + day.min(month.length() - 1)).clamp(Self::FIRST, Self::LAST)
    }

    /// The place in a week that begins with `first`.
    fn place_in_week(self, first: Weekday) -> i64 {
        (self.0 - i64::from(first.0)).rem_euclid(7)
    }

    /// The first or the last day of the week.
    pub(crate) fn end_of_week(self, first: Weekday, is_last: bool) -> Self {
        let place = self.place_in_week(first);
        self.plus_days(if is_last { 6 - place } else { -place })
    }
}

/// A day of the week, 0 for Monday.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Weekday(pub(crate) u8);

impl Weekday {
    pub(crate) const MONDAY: Self = Self(0);

    /// The day with which a week begins in the language that writes its dates
    /// in this form. English is British here.
    pub(crate) fn first_of_week(form: DateForm) -> Self {
        match form {
            DateForm::German | DateForm::International => Self::MONDAY,
        }
    }
}

/// A month: the number of months since the first one of the year 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Month(i64);

impl Month {
    fn of(year: i64, month: u8) -> Self {
        Self((year - 1) * MONTHS_PER_YEAR + i64::from(month) - 1)
    }

    pub(crate) fn year(self) -> i64 {
        self.0.div_euclid(MONTHS_PER_YEAR) + 1
    }

    /// From 1 to 12.
    pub(crate) fn number(self) -> u8 {
        u8::try_from(self.0.rem_euclid(MONTHS_PER_YEAR) + 1).unwrap_or(1)
    }

    /// The month so many months later, or the last one with a day that can be
    /// chosen.
    pub(crate) fn plus(self, months: i64) -> Self {
        let (first, last) = (Day::FIRST.month(), Day::LAST.month());
        Self(self.0.saturating_add(months)).clamp(first, last)
    }

    /// The number of its first day.
    fn start(self) -> i64 {
        let first = Time::from_calendar(CalendarTime {
            year: self.year(),
            month: self.number(),
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
        });
        // Every month that can be shown has a first day.
        first.map_or(0, |first| first.seconds().div_euclid(SECONDS_PER_DAY))
    }

    fn length(self) -> i64 {
        Self(self.0 + 1).start() - self.start()
    }

    /// The first day of the month that can be chosen.
    pub(crate) fn first_day(self) -> Day {
        Day(self.start()).clamp(Day::FIRST, Day::LAST)
    }

    /// The days of the calendar, row by row, with those of the months before
    /// and after it. `None` stands for a day that cannot be chosen.
    pub(crate) fn days(self, first: Weekday) -> [Option<Day>; CELLS] {
        let start = self.start();
        let mut next = start - Day(start).place_in_week(first);
        std::array::from_fn(|_| {
            let day = Day(next);
            next += 1;
            (Day::FIRST..=Day::LAST).contains(&day).then_some(day)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presenter::date::{day_in, text_of};

    const SUNDAY: Weekday = Weekday(6);

    fn day(text: &str) -> Day {
        day_in(text).unwrap()
    }

    fn text(day: Day) -> String {
        text_of(day, DateForm::International)
    }

    /// The first and the last day in the calendar.
    fn ends(month: &str, first: Weekday) -> (String, String) {
        let days = day(month).month().days(first);
        (text(days[0].unwrap()), text(days[CELLS - 1].unwrap()))
    }

    #[test]
    fn a_month_begins_in_the_right_column() {
        let days = |first| {
            let days = day("2026-12-28").month().days(first);
            days.iter()
                .position(|cell| *cell == Some(day("2026-12-01")))
        };
        // 1 December 2026 is a Tuesday.
        assert_eq!(days(Weekday::MONDAY), Some(1));
        assert_eq!(days(SUNDAY), Some(2));
        assert_eq!(
            ends("2026-12-28", Weekday::MONDAY),
            ("2026-11-30".into(), "2027-01-10".into())
        );
    }

    #[test]
    fn a_month_that_begins_with_the_week_begins_at_the_top() {
        // 1 June 2026 is a Monday, 1 February 2026 a Sunday.
        assert_eq!(ends("2026-06-15", Weekday::MONDAY).0, "2026-06-01");
        assert_eq!(ends("2026-02-15", SUNDAY).0, "2026-02-01");
        assert_eq!(ends("2026-02-15", Weekday::MONDAY).0, "2026-01-26");
    }

    #[test]
    fn february_has_29_days_in_a_leap_year() {
        for (month, length) in [
            ("2024-02-01", 29),
            ("2026-02-01", 28),
            ("2000-02-01", 29),
            ("2100-02-01", 28),
            ("2026-12-01", 31),
        ] {
            assert_eq!(day(month).month().length(), length, "{month}");
        }
        assert_eq!(text(day("2028-02-28").plus_days(1)), "2028-02-29");
        assert_eq!(text(day("2027-02-28").plus_days(1)), "2027-03-01");
    }

    #[test]
    fn steps_cross_the_ends_of_months_and_years() {
        assert_eq!(text(day("2026-12-31").plus_days(1)), "2027-01-01");
        assert_eq!(text(day("2027-01-01").plus_days(-7)), "2026-12-25");
        assert_eq!(text(day("2026-01-31").plus_months(1)), "2026-02-28");
        assert_eq!(text(day("2026-01-31").plus_months(-2)), "2025-11-30");
        assert_eq!(text(day("2028-02-29").plus_months(12)), "2029-02-28");
        let month = day("2026-12-31").month().plus(1);
        assert_eq!((month.year(), month.number()), (2027, 1));
        let week = |is_last| text(day("2026-12-30").end_of_week(Weekday::MONDAY, is_last));
        assert_eq!(
            (week(false).as_str(), week(true).as_str()),
            ("2026-12-28", "2027-01-03")
        );
    }

    #[test]
    fn nothing_lies_before_the_first_and_behind_the_last_year() {
        let first = Day::FIRST.month();
        assert_eq!((first.year(), first.number()), (1, 1));
        assert_eq!(first.plus(-1), first);
        // The very first day was a Monday. It cannot be chosen.
        let days = first.days(Weekday::MONDAY);
        assert_eq!((days[0], days[1]), (None, Some(Day::FIRST)));
        assert_eq!(first.first_day(), Day::FIRST);
        assert_eq!(first.days(SUNDAY)[..3], [None, None, Some(Day::FIRST)]);

        let last = Day::LAST.month();
        assert_eq!((last.year(), last.number()), (9999, 12));
        assert_eq!(last.plus(1), last);
        assert_eq!(text(Day::LAST), "9999-12-30");
        assert_eq!(
            last.days(Weekday::MONDAY).iter().flatten().max(),
            Some(&Day::LAST)
        );
        assert_eq!(last.days(Weekday::MONDAY)[CELLS - 1], None);
        for days in [i64::MIN, i64::MAX, -1, 1] {
            assert!((Day::FIRST..=Day::LAST).contains(&Day::FIRST.plus_days(days)));
            assert!((Day::FIRST..=Day::LAST).contains(&Day::LAST.plus_months(days)));
        }
    }

    #[test]
    fn every_day_that_can_be_chosen_can_be_stored() {
        struct Ahead(i32);
        impl crate::system::LocalTime for Ahead {
            fn offset_at(&self, _: i64) -> i32 {
                self.0
            }
        }
        for hours in [-12, 0, 14] {
            for day in [Day::FIRST, Day::LAST] {
                let time = crate::presenter::date::parse(&text(day), &Ahead(hours * 3600));
                assert!(time.is_some(), "{} at {hours}", text(day));
            }
        }
    }
}
