//! The limits for the histories, and what a target with smaller ones needs
//! (SYNC-20, SYNC-22, KDBX-11).

use keemesh_core::{
    edit::{change_entry, set_history_limits},
    merge::{Conflict, Log, Setting, Side, Subject, merge},
    model::{Database, Meta, Value},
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
/// nor with the next change, and the file there is not written for them.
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
        assert!(merged.remote.is_empty());
        retitle(&mut merged.database, "eight", 60);
        assert_eq!(later_titles(&merged.database), titles);
    }
}

/// The example, in which the entry 10 has these titles after each other.
fn with_titles(titles: &[(&str, i64)]) -> Database {
    let mut database = limited(None, None, 0);
    for (title, now) in titles {
        retitle(&mut database, title, *now);
    }
    database
}

/// The same without these earlier versions, and with other limits.
fn without(full: &Database, titles: &[&str], change: impl FnOnce(&mut Meta)) -> Database {
    let mut database = full.clone();
    change(&mut database.meta);
    let entry = database.entry_mut(uuid(10)).unwrap();
    let versions = &mut entry.history.as_mut().unwrap().versions;
    versions.retain(|version| !titles.contains(&version.title()));
    database
}

/// Whether the file at the target has to be written.
fn is_needed(local: &Database, remote: &Database) -> bool {
    let merged = merge(local, remote).unwrap();
    assert_eq!(later_titles(&merged.database), later_titles(local));
    assert!(merged.local.is_empty());
    // It has other limits in any case, and perhaps fewer versions.
    assert!(!merged.is_remote_complete);
    !merged.remote.is_empty()
}

/// The target needs an earlier version only if there is room for it.
#[test]
fn a_version_without_room_at_the_target() {
    let full = with_titles(&[("one", 10), ("two", 20), ("three", 30), ("four", 40)]);
    let old = ["Earlier 10", "Example 10"];
    let items = |items: i32| move |meta: &mut Meta| meta.history_max_items = items.into();
    for (missing, limit, expected) in [
        (vec![], 2, false),
        (vec!["one"], 2, false),
        (vec!["two"], 2, true),
        (vec!["one", "two"], 1, false),
        (vec!["one", "two", "three"], 1, true),
        (vec!["one", "two", "three"], 0, false),
        (vec!["one"], 3, true),
        (vec!["one"], -1, true),
    ] {
        let missing = [old.as_slice(), &missing].concat();
        let target = without(&full, &missing, items(limit));
        let is_needed = is_needed(&full, &target);
        assert_eq!(is_needed, expected, "{missing:?} {limit}");
    }
    // What the target has of its own takes room there as well, here a version from
    // a clock that ran ahead.
    let mut target = without(&full, &["one", "two"], items(2));
    let entry = target.entry_mut(uuid(10)).unwrap();
    let history = &mut entry.history.as_mut().unwrap().versions;
    let mut future = history.pop().unwrap();
    history.clear();
    history.push(future.clone());
    future.times.as_mut().unwrap().last_modified = at(9000).into();
    history.push(future);
    let limited = limited(Some(2), None, 0);
    let mut local = full.clone();
    local.meta = limited.meta;
    let first = merge(&local, &target).unwrap().database;
    assert!(merge(&first, &target).unwrap().remote.is_empty());
}

/// The same with the size. The last version goes as well if it is too large, so the
/// history at the target can be empty.
#[test]
fn a_version_that_is_too_large_for_the_target() {
    let long = "x".repeat(2000);
    let full = with_titles(&[("one", 10), (&long, 20), ("three", 30), ("four", 40)]);
    let old = ["Earlier 10", "Example 10"];
    let size = |size: i64| move |meta: &mut Meta| meta.history_max_size = size.into();
    let long = long.as_str();
    for (missing, limit, expected) in [
        (vec!["one", long], 2000, false),
        (vec!["one", long, "three"], 2000, true),
        (vec!["one", long, "three"], 100, false),
        (vec!["one", long], 6000, true),
        (vec!["one"], 6000, true),
    ] {
        let missing = [old.as_slice(), &missing].concat();
        let is_needed = is_needed(&full, &without(&full, &missing, size(limit)));
        assert_eq!(is_needed, expected, "{missing:?} {limit}");
    }
}

/// A version that has lost in this merge is what somebody has just written. The
/// target gets it although there is no room.
#[test]
fn a_version_that_has_just_lost_is_needed_everywhere() {
    let cases = [
        ((Some(0), None), false),
        ((None, Some(1)), false),
        // It would take the place of an older one there.
        ((Some(1), None), true),
    ];
    for ((items, size), has_room) in cases {
        let old = limited(items, size, 0);
        let mut local = old.clone();
        set_history_limits(&mut local, None, None, at(0));
        local.meta.settings_changed = at(0).into();
        retitle(&mut local, "here", 10);
        let mut remote = old;
        retitle(&mut remote, "there", 20);
        let first = merged(&local, &remote);
        assert!(later_titles(&first.database).contains(&"here".to_owned()));
        assert!(!first.remote.is_empty());
        // Next time it is a version like every other one.
        let next = merged(&first.database, &remote);
        assert_eq!(next.remote.is_empty(), !has_room, "{items:?} {size:?}");
    }
}

/// The time at which the master key was changed is only known here. The newer one
/// counts, but no file is written for it: there are programs that keep their own.
#[test]
fn when_the_master_key_was_changed_is_no_reason_to_write() {
    let with = |changed: i64, is_forced: bool| {
        with(|own| {
            own.meta.master_key_changed = at(changed).into();
            own.meta.master_key_change_forced_once = is_forced.into();
        })
    };
    let (newer, older) = (with(50, false), with(1, true));
    for (local, remote) in [(&newer, &older), (&older, &newer)] {
        let merged = merged(local, remote);
        assert_eq!(
            merged.database.meta.master_key_changed,
            newer.meta.master_key_changed
        );
        assert!(merged.remote.is_empty());
        assert_eq!(merged.local.is_empty(), core::ptr::eq(local, &newer));
    }
}

/// Without a change of the settings nothing is said about them.
#[test]
fn the_same_limits_are_no_conflict() {
    let merged = merged(&database(), &database());
    assert_eq!(merged.log, Log::default());
}
