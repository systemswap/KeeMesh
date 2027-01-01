//! The limits for the histories (SYNC-20, KDBX-11).

use keemesh_core::{
    edit::{change_entry, set_history_limits},
    merge::{Conflict, Log, Setting, Side, Subject},
    model::{Database, Value},
};

use crate::{
    checks::{merged, with},
    example::{at, current, database, uuid},
};

/// Gives the entry 10 a new title.
fn retitle(database: &mut Database, title: &str, now: i64) {
    let mut version = current(database, 10).clone();
    version.set_field("Title", title.into(), false);
    change_entry(database, uuid(10), version, at(now)).unwrap();
}

/// The titles of the earlier versions of the entry 10 that were changed after the
/// example was made.
fn later_titles(database: &Database) -> Vec<String> {
    let versions = database.entry(uuid(10)).unwrap().earlier_versions().iter();
    let titles = versions.map(|version| version.title().to_owned());
    titles.filter(|title| !title.ends_with("10")).collect()
}

fn limited(items: Option<u64>, size: Option<u64>, now: i64) -> Database {
    with(|own| {
        set_history_limits(own, items, size, at(now));
    })
}

fn limits(database: &Database) -> (Option<u64>, Option<u64>) {
    let meta = &database.meta;
    (meta.history_max_items(), meta.history_max_size())
}

fn general(discarded: Side) -> Conflict {
    let subject = Subject::Setting(Setting::General);
    Conflict { subject, discarded }
}

/// The settings of the other side are newer or as old as the own ones. The larger
/// limit counts, each one for itself, and no limit is the largest one.
#[test]
fn a_merge_never_lowers_a_limit() {
    let values = [None, Some(20), Some(5)];
    for (number, large) in values.into_iter().enumerate() {
        for small in values.into_iter().skip(number + 1) {
            for (own, other) in [(large, small), (small, large)] {
                for (own_time, other_time) in [(10, 20), (10, 10)] {
                    let sides = [(own, own_time), (other, other_time)];
                    // The other limit is the other way round.
                    let [local, remote] = sides.map(|(limit, time)| {
                        let size = if limit == large { small } else { large };
                        limited(limit, size.map(|size| size * 1000), time)
                    });
                    let merged = merged(&local, &remote);
                    let size = large.map(|size| size * 1000);
                    assert_eq!(limits(&merged.database), (large, size));
                    let changed = merged.database.meta.settings_changed.get();
                    assert_eq!(changed, Some(at(other_time)));
                    // The user hears about each side that has lost a limit. A newer
                    // one that is larger is an ordinary change.
                    let conflicts = &merged.log.conflicts;
                    assert!(conflicts.contains(&general(Side::Remote)));
                    let is_tie = own_time == other_time;
                    assert_eq!(conflicts.contains(&general(Side::Local)), is_tie);
                    assert_eq!(conflicts.len(), 1 + usize::from(is_tie));
                    assert!(merged.local.others && merged.remote.is_empty());
                }
            }
        }
    }
}

/// At this device the settings are newer, so somebody has changed them here. A
/// smaller limit is what the user wants then.
#[test]
fn a_user_can_lower_a_limit() {
    let (local, remote) = (limited(Some(2), Some(700), 20), limited(None, None, 10));
    let merged = merged(&local, &remote);
    assert_eq!(limits(&merged.database), (Some(2), Some(700)));
    assert_eq!(merged.log, Log::default());
    assert!(merged.local.is_empty() && merged.remote.others);
}

/// A limit that is missing is the default one, and a negative one is none.
#[test]
fn how_a_limit_is_written_does_not_matter() {
    let write = |limit: Value<i32>| with(|own| own.meta.history_max_items = limit);
    let cases = [
        (Value::Absent, 10.into(), true, Some(10)),
        (Value::Absent, 11.into(), false, Some(11)),
        (Value::Absent, 9.into(), false, Some(10)),
        ((-1).into(), (-7).into(), true, None),
        ((-1).into(), 9.into(), false, None),
    ];
    for (one, other, is_same, expected) in cases {
        for (local, remote) in [(&one, &other), (&other, &one)] {
            let merged = merged(&write(local.clone()), &write(remote.clone()));
            assert_eq!(merged.database.meta.history_max_items(), expected);
            assert_eq!(merged.log.conflicts.is_empty(), is_same);
            assert!(merged.remote.is_empty());
        }
    }
}

/// Another device has taken over the time of the settings, but not the limit, or
/// has given them a new time. No version is lost here because of that, neither now
/// nor with the next change.
#[test]
fn a_smaller_limit_elsewhere_costs_nothing() {
    let mut local = limited(Some(2), None, 0);
    let mut remote = local.clone();
    set_history_limits(&mut local, None, None, at(5));
    let titles = ["one", "two", "three", "four", "five", "six", "seven"];
    for (title, now) in titles.iter().zip(10..) {
        for own in [&mut local, &mut remote] {
            retitle(own, title, now);
        }
    }
    for time in [5, 50] {
        remote.meta.settings_changed = at(time).into();
        assert_eq!(later_titles(&remote), titles[4..6]);
        let mut merged = merged(&local, &remote);
        assert_eq!(later_titles(&merged.database), titles[..6]);
        retitle(&mut merged.database, "eight", 60);
        assert_eq!(later_titles(&merged.database), titles);
    }
}

/// Without a change of the settings nothing is said about them.
#[test]
fn the_same_limits_are_no_conflict() {
    let merged = merged(&database(), &database());
    assert_eq!(merged.log, Log::default());
}
