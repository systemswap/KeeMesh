//! The filter for entries whose time is over (UI-16).

use super::found::{Found, Object, Walk};
use crate::{
    error::Result,
    model::{Database, Entry, Time},
};

/// All entries that have expired at the time `now`: expiry is switched on for
/// them, and the time for it has been reached.
///
/// Entries in the recycle bin, at any depth, are left out. Groups for which
/// searching is switched off are not: the filter shows what needs attention
/// in the whole database. An entry whose expiry time is missing or cannot be
/// read has not expired, as nobody knows when it would.
///
/// # Errors
///
/// [`crate::Error::OutOfMemory`].
pub fn expired(database: &Database, now: Time) -> Result<Found<'_>> {
    let mut walk = Walk::new(database, database.meta.recycle_bin());
    while let Some(visited) = walk.next()? {
        for entry in &visited.group.entries {
            if is_expired(entry, now) {
                walk.add(Object::Entry(entry), Some(visited.index))?;
            }
        }
    }
    Ok(walk.finish())
}

fn is_expired(entry: &Entry, now: Time) -> bool {
    let Some(times) = &entry.current.times else {
        return false;
    };
    times.expires() && times.expiry.get().is_some_and(|expiry| expiry <= now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Group, Inheritable, Times, Uuid, Value};

    const NOW: Time = Time::from_seconds(1_000_000);

    fn uuid(number: u8) -> Uuid {
        Uuid::from_bytes([number; 16])
    }

    fn entry(title: &str, expires: Value<bool>, expiry: Value<Time>) -> Entry {
        let mut entry = Entry::with_uuid(Uuid::ZERO);
        entry.current.set_field("Title", title.into(), false);
        entry.current.times = Some(Times {
            expires,
            expiry,
            ..Times::default()
        });
        entry
    }

    fn at(title: &str, seconds: i64) -> Entry {
        entry(title, true.into(), Time::from_seconds(seconds).into())
    }

    fn group(number: u8, entries: Vec<Entry>, groups: Vec<Group>) -> Group {
        Group {
            entries,
            groups,
            ..Group::with_uuid(uuid(number))
        }
    }

    fn titles(database: &Database) -> Vec<String> {
        let found = expired(database, NOW).unwrap();
        let titles = found.matches().iter().map(|found| match found.object {
            Object::Entry(entry) => entry.current.title().to_owned(),
            Object::Group(group) => panic!("{group:?}"),
        });
        titles.collect()
    }

    #[test]
    fn only_a_time_that_has_been_reached_counts() {
        let long_ago = Value::Known(Time::from_seconds(1));
        let mut no_times = Entry::with_uuid(Uuid::ZERO);
        no_times
            .current
            .set_field("Title", "no times".into(), false);
        let entries = vec![
            at("a second ago", 999_999),
            at("now", 1_000_000),
            at("in a second", 1_000_001),
            entry("switched off", false.into(), long_ago.clone()),
            entry("nothing about it", Value::Absent, long_ago.clone()),
            entry("unreadable", Value::Unreadable("x".into()), long_ago),
            entry("no time", true.into(), Value::Absent),
            entry(
                "unreadable time",
                true.into(),
                Value::Unreadable("x".into()),
            ),
            no_times,
        ];
        let database = Database::new(group(1, entries, Vec::new()));
        assert_eq!(titles(&database), ["a second ago", "now"]);
    }

    #[test]
    fn earlier_versions_do_not_count() {
        let mut current = at("current", 2_000_000);
        let old = at("old", 1).current;
        current.history = Some(crate::model::History {
            versions: vec![old],
            ..Default::default()
        });
        let database = Database::new(group(1, vec![current], Vec::new()));
        assert_eq!(titles(&database), [""; 0]);
    }

    #[test]
    fn the_recycle_bin_does_not_count_at_any_depth() {
        let deep = |number: u8, title: &str| {
            let inner = group(number, vec![at(title, 1)], Vec::new());
            (0..50).fold(inner, |inner, _| group(100, Vec::new(), vec![inner]))
        };
        let bin = group(
            9,
            vec![at("in the bin", 1)],
            vec![deep(10, "deep in the bin")],
        );
        let mut off = group(3, vec![at("searching off", 1)], Vec::new());
        off.searching_enabled = Inheritable::No.into();
        let mut database = Database::new(group(
            1,
            vec![at("top", 1)],
            vec![
                group(2, vec![at("before", 1)], vec![bin]),
                off,
                deep(4, "deep"),
            ],
        ));
        database.meta.recycle_bin = uuid(9).into();
        assert_eq!(
            titles(&database),
            ["top", "before", "searching off", "deep"]
        );

        // Switching the recycle bin off does not turn deleted entries into
        // ordinary ones.
        database.meta.recycle_bin_enabled = false.into();
        assert_eq!(titles(&database).len(), 4);
        database.meta.recycle_bin = Value::Absent;
        assert_eq!(titles(&database).len(), 6);
        // A file that calls the whole database a recycle bin.
        database.meta.recycle_bin = uuid(1).into();
        assert_eq!(titles(&database).len(), 6);
    }

    #[test]
    fn every_match_has_its_path() {
        let inner = group(3, vec![at("x", 1)], Vec::new());
        let database = Database::new(group(
            1,
            Vec::new(),
            vec![group(2, Vec::new(), vec![inner])],
        ));
        let found = expired(&database, NOW).unwrap();
        let path = found.path(&found.matches()[0]);
        let path: Vec<Uuid> = path.iter().map(|group| group.uuid).collect();
        assert_eq!(path, [1, 2, 3].map(uuid));
    }
}
