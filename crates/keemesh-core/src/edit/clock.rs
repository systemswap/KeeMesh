//! The times that a change sets.

use crate::model::{Time, Times, Value};

/// The last second that the original can express, at the end of the year 9999.
/// It could not open a file with a later one.
const LAST_SECOND: i64 = 315_537_897_599;

/// The time of a change: the current one or, if the clock is not past the
/// time that is already there, a second more than that one (KDBX-10).
///
/// The clock of a device can be behind that of another one. Without the extra
/// second its change would lose against an older version in the next merge
/// (SYNC-16 to SYNC-18). Only a time at the end of the calendar cannot grow.
pub(super) fn after(now: Time, previous: &Value<Time>) -> Time {
    let Some(previous) = previous.get() else {
        return now;
    };
    now.max(second_after(previous))
}

/// The time one second later. Only a time at the end of the calendar cannot
/// grow.
pub(crate) fn second_after(time: Time) -> Time {
    let next = time.seconds().saturating_add(1).min(LAST_SECOND);
    Time::from_seconds(next).max(time)
}

/// Notes that an object was used.
fn note_use(times: &mut Times, now: Time) {
    let before = times.last_accessed.get_or(now);
    times.last_accessed = now.max(before).into();
    times.usage_count = times.usage_count.get_or(0).saturating_add(1).into();
}

/// Notes that the content of an object was changed, which also counts as a
/// use, as in the original.
pub(super) fn note_change(times: &mut Times, now: Time) {
    let changed = after(now, &times.last_modified);
    times.last_modified = changed.into();
    note_use(times, changed);
}

/// Notes that an object got another place.
pub(super) fn note_move(times: &mut Times, now: Time) {
    times.location_changed = after(now, &times.location_changed).into();
}

/// The times of a new object. All of them are there, because the original
/// writes them all.
pub(super) fn new_times(now: Time) -> Times {
    Times {
        created: now.into(),
        last_modified: now.into(),
        last_accessed: now.into(),
        expiry: now.into(),
        expires: false.into(),
        usage_count: 0.into(),
        location_changed: now.into(),
        ..Times::default()
    }
}

/// The time for the record of a deletion. It is later than the last change
/// and the last move of the object, so that no merge takes the object for one
/// that was changed after its deletion (SYNC-18).
pub(super) fn deletion_time(times: Option<&Times>, now: Time) -> Time {
    times.map_or(now, |times| {
        after(now, &times.last_modified).max(after(now, &times.location_changed))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: i64) -> Time {
        Time::from_seconds(seconds)
    }

    #[test]
    fn a_change_is_always_later_than_the_one_before() {
        for (now, previous, expected) in [
            (100, 50, 100),
            (100, 99, 100),
            (100, 100, 101),
            (100, 5000, 5001),
            (-5, -5, -4),
        ] {
            assert_eq!(after(at(now), &at(previous).into()), at(expected));
        }
        assert_eq!(after(at(100), &Value::Absent), at(100));
        assert_eq!(after(at(100), &Value::Unreadable("x".into())), at(100));
    }

    #[test]
    fn a_time_never_leaves_the_calendar_of_the_original() {
        for (previous, expected) in [
            (LAST_SECOND - 1, LAST_SECOND),
            (LAST_SECOND, LAST_SECOND),
            (LAST_SECOND + 1, LAST_SECOND + 1),
            (i64::MAX, i64::MAX),
        ] {
            assert_eq!(after(at(100), &at(previous).into()), at(expected));
        }
    }

    #[test]
    fn a_change_is_also_a_use() {
        let mut times = Times {
            last_modified: at(200).into(),
            last_accessed: at(500).into(),
            usage_count: 7.into(),
            ..Times::default()
        };
        note_change(&mut times, at(100));
        assert_eq!(times.last_modified.get(), Some(at(201)));
        assert_eq!(times.last_accessed.get(), Some(at(500)));
        assert_eq!(times.usage_count.get(), Some(8));
        note_change(&mut times, at(900));
        assert_eq!(times.last_modified.get(), Some(at(900)));
        assert_eq!(times.last_accessed.get(), Some(at(900)));

        let mut empty = Times {
            usage_count: u64::MAX.into(),
            ..Times::default()
        };
        note_change(&mut empty, at(100));
        assert_eq!(empty.last_modified.get(), Some(at(100)));
        assert_eq!(empty.last_accessed.get(), Some(at(100)));
        assert_eq!(empty.usage_count.get(), Some(u64::MAX));
    }

    #[test]
    fn a_deletion_is_later_than_the_last_change_and_the_last_move() {
        let times = |modified, moved| Times {
            last_modified: at(modified).into(),
            location_changed: at(moved).into(),
            ..Times::default()
        };
        assert_eq!(deletion_time(Some(&times(10, 20)), at(100)), at(100));
        assert_eq!(deletion_time(Some(&times(100, 20)), at(100)), at(101));
        assert_eq!(deletion_time(Some(&times(10, 300)), at(100)), at(301));
        assert_eq!(deletion_time(Some(&Times::default()), at(100)), at(100));
        assert_eq!(deletion_time(None, at(100)), at(100));
    }
}
