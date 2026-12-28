//! What the file at the target lacks although nobody has to write it again:
//! what the program that saves it leaves out each time (SYNC-22).

use keemesh_core::{
    merge::merge,
    model::{Database, EntryVersion},
};

use crate::{
    checks::with,
    example::{at, current, uuid},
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
