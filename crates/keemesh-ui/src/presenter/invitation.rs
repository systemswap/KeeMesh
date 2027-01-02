//! When the program may ask for support by itself (UI-60).
//!
//! Only two days count, and both stay on this device: the first one with the program,
//! and the first one on which it may ask again. Something that cannot be read, or a
//! clock that stands before the first day, means "not now".

use keemesh_service::config::{Config, DayText};

use super::{
    calendar::Day,
    date::{self, DateForm},
};

/// So many days have to be over since the first one.
const DAYS_AT_FIRST: i64 = 30;

/// So many months have to be over since the program has asked.
const MONTHS_AFTER_INVITATION: i64 = 9;

/// So many months have to be over since the user has gone to support it.
const MONTHS_AFTER_SUPPORT: i64 = 18;

/// Whether the program may ask today.
pub(crate) fn is_due(config: &Config, today: Day) -> bool {
    let first = config.first_day.as_ref().and_then(read);
    let is_known_enough = first.is_some_and(|first| first.plus_days(DAYS_AT_FIRST) <= today);
    let again = config.no_invitation_before.as_ref();
    is_known_enough && again.is_none_or(|day| read(day).is_some_and(|day| day <= today))
}

/// Remembers the first day, if there is none yet.
pub(crate) fn note_first_day(config: &mut Config, today: Day) {
    config.first_day.get_or_insert_with(|| written(today));
}

/// The program asks by itself. If the answer is no support, this is the day that counts.
pub(crate) fn note_invitation(config: &mut Config, today: Day) {
    config.no_invitation_before = Some(written(today.plus_months(MONTHS_AFTER_INVITATION)));
}

/// The user has chosen to support the program.
pub(crate) fn note_support(config: &mut Config, today: Day) {
    config.no_invitation_before = Some(written(today.plus_months(MONTHS_AFTER_SUPPORT)));
}

fn read(day: &DayText) -> Option<Day> {
    date::day_in(&day.0)
}

fn written(day: Day) -> DayText {
    DayText(date::text_of(day, DateForm::International))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> Day {
        date::day_in(text).expect(text)
    }

    fn config(first: Option<&str>, again: Option<&str>) -> Config {
        let text = |day: &str| DayText(day.to_owned());
        let mut config = Config::default();
        config.first_day = first.map(text);
        config.no_invitation_before = again.map(text);
        config
    }

    fn again(config: &Config) -> &str {
        &config.no_invitation_before.as_ref().unwrap().0
    }

    #[test]
    fn nobody_is_asked_in_the_first_thirty_days() {
        for (first, today, expected) in [
            ("2027-01-02", "2027-01-02", false),
            // 29, 30 and 31 days later.
            ("2027-01-02", "2027-01-31", false),
            ("2027-01-02", "2027-02-01", true),
            ("2027-01-02", "2027-02-02", true),
            // The same over the end of a February with 29 days, and of a year.
            ("2028-02-15", "2028-03-15", false),
            ("2028-02-15", "2028-03-16", true),
            ("2027-12-15", "2028-01-13", false),
            ("2027-12-15", "2028-01-14", true),
            ("2027-01-02", "2031-06-30", true),
            // The clock was set back.
            ("2027-01-02", "2027-01-01", false),
            ("2027-01-02", "2026-06-30", false),
        ] {
            let config = config(Some(first), None);
            assert_eq!(is_due(&config, day(today)), expected, "{first}, {today}");
        }
    }

    #[test]
    fn what_cannot_be_read_is_no_reason_to_ask() {
        let (first, past) = ("2027-01-02", "2028-01-02");
        let today = day("2030-01-02");
        assert!(is_due(&config(Some(first), Some(past)), today));
        assert!(!is_due(&config(None, None), today));
        assert!(!is_due(&config(None, Some(past)), today));
        for unreadable in [
            "",
            "soon",
            "2027-02-30",
            "2027-13-01",
            "27-01-02",
            "20270102",
        ] {
            let with_first = config(Some(unreadable), Some(past));
            assert!(!is_due(&with_first, today), "{unreadable}");
            let with_again = config(Some(first), Some(unreadable));
            assert!(!is_due(&with_again, today), "{unreadable}");
        }
    }

    #[test]
    fn it_takes_months_until_the_next_time() {
        // Today, and the first day after an invitation and after support.
        for (today, later, after_support) in [
            ("2027-02-01", "2027-11-01", "2028-08-01"),
            ("2027-12-31", "2028-09-30", "2029-06-30"),
            // A shorter month counts to its end, with and without 29 February.
            ("2027-05-31", "2028-02-29", "2028-11-30"),
            ("2028-05-31", "2029-02-28", "2029-11-30"),
            ("2027-08-31", "2028-05-31", "2029-02-28"),
            ("2028-02-29", "2028-11-29", "2029-08-29"),
        ] {
            let mut config = config(Some("2026-01-01"), None);
            assert!(is_due(&config, day(today)));
            for (note, expected) in [
                (note_invitation as fn(&mut Config, Day), later),
                (note_support, after_support),
            ] {
                note(&mut config, day(today));
                assert_eq!(again(&config), expected, "{today}");
                assert!(!is_due(&config, day(today)));
                assert!(!is_due(&config, day(expected).plus_days(-1)), "{expected}");
                assert!(is_due(&config, day(expected)), "{expected}");
                assert!(is_due(&config, day(expected).plus_days(1)), "{expected}");
            }
        }
    }

    #[test]
    fn the_first_day_is_noted_once() {
        let mut config = Config::default();
        note_first_day(&mut config, day("2027-01-02"));
        note_first_day(&mut config, day("2027-03-04"));
        assert_eq!(config.first_day, Some(DayText("2027-01-02".to_owned())));
        // Nobody knows what it says, so nobody writes over it.
        config.first_day = Some(DayText("soon".to_owned()));
        note_first_day(&mut config, day("2027-03-04"));
        assert_eq!(config.first_day, Some(DayText("soon".to_owned())));
    }
}
