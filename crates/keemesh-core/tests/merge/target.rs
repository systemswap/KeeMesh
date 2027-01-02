//! What the file at the target lacks although nobody has to write it again:
//! what the program that saves it leaves out each time (SYNC-22).

use keemesh_core::{
    merge::merge,
    model::{Database, EntryVersion},
};

use crate::{
    checks::with,
    example::{at, current, uuid},
    lacking::size_when_saved,
};

/// A version of the entry 10 with this title, changed at this time.
fn version(database: &Database, title: &str, changed: i64) -> EntryVersion {
    let mut version = current(database, 10).clone();
    version.set_field("Title", title.into(), false);
    version.times.as_mut().unwrap().last_modified = at(changed).into();
    version
}

/// The example, in which the entry 10 has these earlier versions and was changed
/// at the second 50.
fn with_earlier(earlier: &[(&str, i64)]) -> Database {
    with(|database| {
        let versions = earlier.iter();
        let versions = versions.map(|(title, changed)| version(database, title, *changed));
        let versions = versions.collect();
        let current = version(database, "current", 50);
        let entry = database.entry_mut(uuid(10)).unwrap();
        entry.history.as_mut().unwrap().versions = versions;
        entry.current = current;
    })
}

/// The titles of the earlier versions of the entry 10 behind a merge, and
/// whether the target has to be written.
fn after_merge(local: &Database, remote: &Database) -> (Vec<String>, bool) {
    let merged = merge(local, remote).unwrap();
    let entry = merged.database.entry(uuid(10)).unwrap();
    let titles = entry.earlier_versions().iter().map(EntryVersion::title);
    let titles = titles.map(str::to_owned).collect();
    (titles, !merged.remote.is_empty())
}

/// There are programs that keep one version for each second. All of them stay
/// here.
#[test]
fn one_version_of_each_second_is_enough_for_the_target() {
    let both = [("left", 10), ("right", 10), ("later", 20)];
    let mut both = with_earlier(&both);
    // In the order that every merge gives them.
    both = merge(&both, &with_earlier(&[])).unwrap().database;
    let (all, _) = after_merge(&both, &both);
    assert_eq!(all.len(), 3);
    for one in ["left", "right"] {
        let one = with_earlier(&[(one, 10), ("later", 20)]);
        assert_eq!(after_merge(&both, &one), (all.clone(), false));
        // The other side takes the second one.
        let back = merge(&one, &both).unwrap();
        assert!(back.local.others && back.remote.is_empty());
        assert!(back.database == both);
    }
    // Without any version of the second, the target lacks something.
    let without = with_earlier(&[("later", 20)]);
    assert_eq!(after_merge(&both, &without), (all, true));
}

/// Nobody at the target has seen a version that has lost in this merge, so
/// another one of the same second is not enough.
#[test]
fn a_version_that_has_just_lost_goes_to_the_target() {
    let remote = with_earlier(&[("theirs", 10)]);
    let own = with(|database| {
        let own = version(database, "own", 10);
        let entry = database.entry_mut(uuid(10)).unwrap();
        entry.history.as_mut().unwrap().versions.clear();
        entry.current = own;
    });
    let first = merge(&own, &remote).unwrap();
    assert_eq!(first.log.changed_on_both_sides.len(), 1);
    assert!(first.remote.others);
    // It was there. If the target does not have it any more, the program there
    // has dropped it.
    let second = merge(&first.database, &remote).unwrap();
    assert!(second.database == first.database);
    assert!(second.remote.is_empty());
}

/// As [`with_earlier`], with this limit for the number of earlier versions.
fn limited(earlier: &[(&str, i64)], limit: i32) -> Database {
    let mut database = with_earlier(earlier);
    database.meta.history_max_items = limit.into();
    database
}

/// The original removes the oldest versions of a file when it opens it, and only
/// then one of two that have the same second. So both of them take room.
#[test]
fn two_versions_of_one_second_take_the_room_of_two() {
    let all = [("oldest", 5), ("left", 10), ("right", 10), ("later", 20)];
    let theirs = [("left", 10), ("later", 20)];
    for (own, limit, needs_it) in [(3, 3, false), (4, 4, true), (-1, 3, true)] {
        // It has more versions than the limit from another time.
        let mut database = merge(&limited(&all, -1), &limited(&[], -1))
            .unwrap()
            .database;
        database.meta.history_max_items = own.into();
        let after = after_merge(&database, &limited(&theirs, limit));
        assert_eq!((after.0.len(), after.1), (4, needs_it), "{own} and {limit}");
    }
}

/// The target has a version with a time behind the last change. In a full history, this
/// program gives up such a version first, because a clock that is ahead is no reason to
/// keep it. The original goes by the times alone, so the version stays there and takes
/// the room of another one.
#[test]
fn a_version_that_only_the_target_keeps_takes_room_there() {
    let own = [("first", 10), ("second", 20), ("third", 30), ("ahead", 70)];
    let theirs = [("third", 30), ("only there", 60), ("ahead", 70)];
    let titles = own.map(|(title, _)| title.to_owned()).to_vec();
    for (limit, needs_it) in [(3, false), (4, true)] {
        let after = after_merge(&limited(&own, 3), &limited(&theirs, limit));
        assert_eq!(after, (titles.clone(), needs_it), "limit {limit}");
    }
}

/// Of two versions of one second the original removes the first one in the file first,
/// takes the first one of another file, and keeps the last one of its own file. That
/// makes a difference if only one of them is small enough.
#[test]
fn of_two_versions_of_one_second_the_place_in_the_file_decides() {
    let large = "large".repeat(100);
    let of = |earlier: &[(&str, i64)]| {
        let mut database = limited(earlier, -1);
        database.meta.history_max_size = (-1).into();
        database
    };
    let size = size_when_saved(current(&of(&[]), 10));
    // Room for two small ones.
    let limit = i64::try_from(2 * size + 100).unwrap();
    for is_small_first in [false, true] {
        let mut both = [(&*large, 10), ("small", 10)];
        if is_small_first {
            both.reverse();
        }
        let later = ("later", 20);
        let (own, mut target) = (of(&[both[0], both[1], later]), of(&[later]));
        target.meta.history_max_size = limit.into();
        assert_eq!(after_merge(&own, &target).1, is_small_first);
        let mut own_limited = own.clone();
        own_limited.meta.history_max_size = limit.into();
        assert_eq!(after_merge(&own_limited, &target).1, !is_small_first);

        let mut target = of(&both);
        target.meta.history_max_size = limit.into();
        let own = of(&[("older", 5), both[0], both[1]]);
        assert_eq!(after_merge(&own, &target).1, !is_small_first);
    }
}
