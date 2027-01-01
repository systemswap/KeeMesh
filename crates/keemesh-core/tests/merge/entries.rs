//! Which version of an entry becomes the current one and what its history has
//! then (SYNC-16, SYNC-16a, SYNC-21a, KDBX-11).

use keemesh_core::{
    edit::{change_entry, remove_versions, restore_version, set_history_limits},
    merge::{
        Change, ChangedOnBothSides, Checksum, Merged, ObjectChange, ObjectKind, Side, checksum,
        merge,
    },
    model::{Database, EntryVersion, Value},
};

use crate::{
    checks::{changed, merged, times_mut, versions, with},
    example::{at, current, database, entry, uuid},
};

/// Gives the entry 10 another title and password, as a user does.
fn retitle(database: &mut Database, title: &str, now: i64) {
    let mut version = current(database, 10).clone();
    version.set_field("Title", title.into(), false);
    version.set_field("Password", format!("new {title}").as_str().into(), true);
    assert_eq!(change_entry(database, uuid(10), version, at(now)), Ok(true));
}

fn titles(database: &Database) -> Vec<String> {
    let versions = versions(database, 10).into_iter();
    versions.map(|(title, _)| title).collect()
}

fn sum(version: &EntryVersion) -> Checksum {
    checksum(version).unwrap()
}

/// The entries that the log names, with the title of the version that it
/// means and whether this one is in the history of the merged entry.
fn named(merged: &Merged) -> Vec<(u8, String, bool)> {
    let find = |both: &ChangedOnBothSides| {
        let entry = merged.database.entry(both.entry).unwrap();
        let mut history = entry.earlier_versions().iter();
        let version = history.find(|version| {
            let time = version
                .times
                .as_ref()
                .and_then(|times| times.last_modified.get());
            time == both.modified && sum(version) == both.checksum
        });
        let title = version.map_or("", EntryVersion::title).to_owned();
        assert_eq!(both.is_kept, version.is_some());
        (both.entry.as_bytes()[0], title, both.is_kept)
    };
    assert!(merged.log.possibly_changed_on_both_sides.is_empty());
    merged.log.changed_on_both_sides.iter().map(find).collect()
}

#[test]
fn the_newer_version_counts_and_the_other_one_goes_into_the_history() {
    let first = with(|own| retitle(own, "first", 10));
    let second = with(|own| retitle(own, "second", 20));
    let merged = merged(&first, &second);
    let expected = [
        ("second".into(), Some(20)),
        ("Earlier 10".into(), Some(-950)),
        ("Example 10".into(), Some(-900)),
        ("first".into(), Some(10)),
    ];
    assert_eq!(versions(&merged.database, 10), expected);
    // The whole entry counts, not the single field.
    let entry = merged.database.entry(uuid(10)).unwrap();
    assert_eq!(entry.current.text("Password"), "new second");
    assert_eq!(entry.earlier_versions()[2].text("Password"), "new first");
    let change = |change| ObjectChange {
        uuid: uuid(10),
        kind: ObjectKind::Entry,
        change,
    };
    assert_eq!(merged.local.objects, [change(Change::Changed)]);
    // The other side only gets the history.
    assert_eq!(merged.remote.objects, []);
    assert!(merged.remote.others);
    assert_eq!(named(&merged), [(10, "first".into(), true)]);
}

/// Of two versions of the same second both sides choose the same one, and the
/// other one is kept.
#[test]
fn two_changes_in_the_same_second() {
    for titles in [["first", "second"], ["one", "two"], ["a", "b"], ["b", "c"]] {
        let [first, second] = titles.map(|title| with(|own| retitle(own, title, 10)));
        let greater = sum(current(&first, 10)) > sum(current(&second, 10));
        let [winner, loser] = if greater {
            titles
        } else {
            [titles[1], titles[0]]
        };
        let merged = merged(&first, &second);
        let expected = [
            (winner.into(), Some(10)),
            ("Earlier 10".into(), Some(-950)),
            ("Example 10".into(), Some(-900)),
            (loser.into(), Some(10)),
        ];
        assert_eq!(versions(&merged.database, 10), expected);
        assert_eq!(named(&merged), [(10, loser.into(), true)]);
    }
}

/// A side that only is not up to date takes over the newer version. Nothing
/// was changed on both sides.
#[test]
fn a_change_on_one_side_is_not_named() {
    let old = database();
    let mut new = old.clone();
    for (title, now) in [("one", 10), ("two", 20), ("three", 30)] {
        retitle(&mut new, title, now);
        let merged = merged(&old, &new);
        assert!(merged.database == new);
        assert_eq!(merged.local.count(ObjectKind::Entry, Change::Changed), 1);
        assert!(merged.remote.is_empty());
        assert_eq!(merged.log, Default::default());
    }
}

/// The next merge with either side finds the version in the history and does
/// not name it any more.
#[test]
fn a_merged_entry_is_named_only_once() {
    let first = with(|own| retitle(own, "first", 10));
    let second = with(|own| retitle(own, "second", 20));
    let merged = merged(&first, &second).database;
    for side in [&first, &second] {
        for (local, remote) in [(&merged, side), (side, &merged)] {
            let again = merge(local, remote).unwrap();
            assert!(again.database == merged);
            assert_eq!(again.log, Default::default());
        }
    }
    // A change of the merged entry is one on one side.
    let mut changed = merged.clone();
    retitle(&mut changed, "third", 30);
    for side in [&first, &second, &merged] {
        let again = self::merged(&changed, side);
        assert!(again.database == changed);
        assert_eq!(again.log, Default::default());
    }
}

/// The time says which version is the current one, also if its device did not
/// know that the entry had been changed already.
#[test]
fn a_device_whose_clock_is_behind() {
    let first = with(|own| retitle(own, "first", 1000));
    let mut second = database();
    retitle(&mut second, "second", 10);
    retitle(&mut second, "third", 20);
    let merged = merged(&first, &second);
    assert_eq!(
        titles(&merged.database),
        ["first", "Earlier 10", "Example 10", "second", "third"]
    );
    assert_eq!(named(&merged), [(10, "third".into(), true)]);
}

/// Without a time a version is older than every other one.
#[test]
fn a_version_without_a_time() {
    let dated = with(|own| retitle(own, "dated", 10));
    for value in [Value::Absent, Value::Unreadable("then".into())] {
        let undated = with(|own| {
            retitle(own, "undated", 20);
            times_mut(own, 10).last_modified = value.clone();
        });
        let merged = merged(&dated, &undated);
        assert_eq!(
            titles(&merged.database),
            ["dated", "undated", "Earlier 10", "Example 10"]
        );
        assert_eq!(named(&merged), [(10, "undated".into(), true)]);
    }
}

/// The same content at different times is not a change on both sides, and the
/// history gets no second copy of it.
#[test]
fn the_same_content_at_another_time() {
    let first = with(|own| retitle(own, "same", 10));
    let second = with(|own| retitle(own, "same", 20));
    let merged = merged(&first, &second);
    assert_eq!(
        titles(&merged.database),
        ["same", "Earlier 10", "Example 10"]
    );
    assert_eq!(changed(current(&merged.database, 10)), Some(20));
    assert_eq!(named(&merged), []);
}

/// Two versions of a history with the same time are both kept.
#[test]
fn histories_with_the_same_times() {
    let earlier = |title: &'static str| {
        with(move |own| {
            let entry = own.entry_mut(uuid(10)).unwrap();
            let version = &mut entry.history.as_mut().unwrap().versions[0];
            version.set_field("Title", title.into(), false);
        })
    };
    let merged = merged(&earlier("left"), &earlier("right"));
    let mut found = titles(&merged.database);
    found.sort();
    assert_eq!(found, ["Example 10", "left", "right"]);
    assert_eq!(named(&merged), []);
    // In the order of their checksums, which is the same everywhere.
    let history = merged.database.entry(uuid(10)).unwrap().earlier_versions();
    assert!(sum(&history[0]) < sum(&history[1]));
}

/// The limits that were changed last hold for the merged histories, whatever
/// each side had before.
#[test]
fn different_limits_for_the_history() {
    let long = |limit: Option<u64>, now: i64| {
        with(|own| {
            set_history_limits(own, limit, None, at(now));
            for (title, now) in [("one", 10), ("two", 20), ("three", 30), ("four", 40)] {
                retitle(own, title, now);
            }
        })
    };
    let short = merged(&long(Some(2), 2), &long(Some(10), 1)).database;
    assert_eq!(short.meta.history_max_items(), Some(2));
    assert_eq!(titles(&short), ["four", "two", "three"]);
    // Only the side on which somebody has lowered the limit loses versions.
    for (local, remote) in [
        (long(Some(10), 2), long(Some(2), 1)),
        (long(Some(10), 1), long(Some(2), 2)),
        (long(Some(2), 1), long(Some(10), 2)),
    ] {
        let all = merged(&local, &remote).database;
        assert_eq!(all.meta.history_max_items(), Some(10));
        assert_eq!(
            titles(&all),
            ["four", "Earlier 10", "Example 10", "one", "two", "three"]
        );
    }
}

/// The version that the merge has replaced is never the one that a limit
/// removes, however old it is.
#[test]
fn the_losing_version_stays_on_top_of_the_limits() {
    for (items, size) in [
        (Some(1), None),
        (Some(2), None),
        (None, Some(300)),
        (None, Some(1)),
    ] {
        let mut old = database();
        set_history_limits(&mut old, items, size, at(0));
        let mut first = old.clone();
        retitle(&mut first, "first", 10);
        let mut second = old.clone();
        for (title, now) in [("one", 20), ("two", 30), ("three", 40)] {
            retitle(&mut second, title, now);
        }
        let merged = merged(&first, &second);
        let titles = titles(&merged.database);
        assert_eq!(titles[0], "three");
        for kept in ["first", "two"] {
            assert!(titles.iter().any(|title| title == kept), "{titles:?}");
        }
        assert_eq!(named(&merged), [(10, "first".into(), true)]);

        // The next change shortens the history as always.
        let mut changed = merged.database;
        retitle(&mut changed, "four", 50);
        let number = changed.entry(uuid(10)).unwrap().earlier_versions().len();
        assert_eq!(
            number,
            items.map_or(1, |items| usize::try_from(items).unwrap())
        );
        assert_eq!(self::titles(&changed).last().unwrap(), "three");
    }
}

/// A clock that ran ahead has written versions from the future. They are not
/// a reason to forget what was replaced last on either side.
#[test]
fn versions_from_the_future_are_the_first_to_go() {
    let mut old = with(|own| {
        let entry = own.entry_mut(uuid(10)).unwrap();
        let history = entry.history.as_mut().unwrap();
        for (title, seconds) in [("future 1", 9000), ("future 2", 9001)] {
            let mut version = history.versions[0].clone();
            version.set_field("Title", title.into(), false);
            version.times.as_mut().unwrap().last_modified = at(seconds).into();
            history.versions.insert(0, version);
        }
    });
    set_history_limits(&mut old, Some(3), None, at(0));
    let mut first = old.clone();
    retitle(&mut first, "first", 10);
    let mut second = old.clone();
    retitle(&mut second, "second", 20);
    let merged = merged(&first, &second);
    assert_eq!(
        titles(&merged.database),
        ["second", "Earlier 10", "Example 10", "first"]
    );
    assert_eq!(named(&merged), [(10, "first".into(), true)]);
}

/// With a limit of zero nobody wants a history. The log says that the version
/// is in no history, and the caller still has it.
#[test]
fn a_database_without_histories() {
    for (items, size) in [(Some(0), None), (None, Some(0))] {
        let mut old = database();
        set_history_limits(&mut old, items, size, at(0));
        let mut first = old.clone();
        retitle(&mut first, "first", 10);
        let mut second = old.clone();
        retitle(&mut second, "second", 20);
        let merged = merged(&first, &second);
        assert_eq!(titles(&merged.database), ["second"]);
        assert!(merged.log.changed_on_both_sides.is_empty());
        let [named] = merged.log.possibly_changed_on_both_sides.as_slice() else {
            panic!("one entry");
        };
        assert_eq!((named.entry, named.is_kept), (uuid(10), false));
        assert_eq!(named.checksum, sum(current(&first, 10)));

        // The side with the newer version had a history until now.
        let mut keeps = database();
        retitle(&mut keeps, "first", 10);
        let mut changed = database();
        retitle(&mut changed, "second", 20);
        set_history_limits(&mut keeps, items, size, at(30));
        let merged = self::merged(&keeps, &changed);
        assert_eq!(titles(&merged.database), ["second"]);
        let named = &merged.log.changed_on_both_sides;
        assert_eq!(
            named.iter().map(|both| both.is_kept).collect::<Vec<_>>(),
            [false]
        );
    }
}

/// Nothing in the format says that a version was removed from a history. The
/// other device still has it and brings it back.
#[test]
fn a_removed_version_comes_back() {
    let old = database();
    let mut removed = old.clone();
    let count = remove_versions(&mut removed, uuid(10), |_| true, at(10));
    assert_eq!(count, Ok(1));
    let merged = merged(&removed, &old);
    assert_eq!(titles(&merged.database), ["Example 10", "Earlier 10"]);
    assert_eq!(named(&merged), []);
}

#[test]
fn a_restored_version_counts_as_the_newest_one() {
    let mut restored = database();
    let result = restore_version(&mut restored, uuid(10), 0, at(20));
    assert_eq!(result, Ok(true));
    let changed = with(|own| retitle(own, "changed", 10));
    let merged = merged(&restored, &changed);
    assert_eq!(
        titles(&merged.database),
        ["Earlier 10", "Earlier 10", "Example 10", "changed"]
    );
    assert_eq!(named(&merged), [(10, "changed".into(), true)]);
}

/// The uses of both devices count, but they are never a reason to write a
/// file.
#[test]
fn the_greater_number_of_uses_and_the_later_one_count() {
    let used = |seconds, count| {
        with(move |own| {
            let times = times_mut(own, 10);
            times.last_accessed = at(seconds).into();
            times.usage_count = count;
        })
    };
    for (first, second, expected) in [
        (used(5, 9.into()), used(7, 4.into()), (7, Some(9))),
        (used(7, Value::Absent), used(5, 4.into()), (7, Some(4))),
        (
            used(7, Value::Unreadable("x".into())),
            used(5, 4.into()),
            (7, Some(4)),
        ),
    ] {
        let merged = merged(&first, &second);
        let times = current(&merged.database, 10).times.as_ref().unwrap();
        let found = (times.last_accessed.get(), times.usage_count.get());
        assert_eq!(found, (Some(at(expected.0)), expected.1));
        assert!(merged.local.is_empty() && merged.remote.is_empty());
        assert_eq!(merged.log, Default::default());
    }
}

#[test]
fn an_entry_that_only_one_side_has_is_taken_as_it_is() {
    let more = with(|own| {
        let group = own.group_mut(uuid(5)).unwrap();
        group.entries.push(entry(99));
    });
    let merged = merged(&database(), &more);
    assert!(merged.database == more);
    let new = ObjectChange {
        uuid: uuid(99),
        kind: ObjectKind::Entry,
        change: Change::New,
    };
    assert_eq!(merged.local.objects, [new]);
    assert!(!merged.local.others);
    assert!(merged.remote.is_empty());
}

#[test]
fn both_inputs_stay_as_they_are() {
    let first = with(|own| retitle(own, "first", 10));
    let second = with(|own| retitle(own, "second", 20));
    let before = (first.clone(), second.clone());
    let merged = merge(&first, &second).unwrap();
    assert!((first, second) == before);
    assert_eq!(merged.log.changed_on_both_sides.len(), 1);
    assert!(Side::Local < Side::Remote);
}
