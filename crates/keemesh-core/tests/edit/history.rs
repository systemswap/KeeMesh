//! The limits for the history (KDBX-11).

use keemesh_core::{
    edit::{
        change_entry, estimated_size, move_to, remove_versions, restore_version, set_history_limits,
    },
    model::{
        Association, AutoType, CustomData, CustomDataItem, Database, EntryVersion, History, Time,
        Times, Uuid, Value,
    },
};

use crate::example::{at, attachment, current, database, times, uuid};

/// A version with nothing but a title and the time of its last change.
fn version(title: &str, modified: Option<i64>) -> EntryVersion {
    let mut version = EntryVersion::with_uuid(uuid(20));
    version.set_field("Title", title.into(), false);
    version.times = Some(Times {
        last_modified: modified.map_or(Value::Absent, |seconds| at(seconds).into()),
        ..Times::default()
    });
    version
}

/// The example with these versions in the history of the entry 20.
fn with_history(versions: &[(&str, Option<i64>)]) -> Database {
    let mut database = database();
    let versions = versions.iter().map(|(title, time)| version(title, *time));
    database.entry_mut(uuid(20)).unwrap().history = Some(History {
        versions: versions.collect(),
        ..History::default()
    });
    database
}

fn titles(database: &Database) -> Vec<&str> {
    let entry = database.entry(uuid(20)).unwrap();
    let versions = entry.earlier_versions().iter();
    versions.map(EntryVersion::title).collect()
}

fn change(database: &mut Database, title: &str, now: i64) {
    let mut version = current(database, 20).clone();
    version.set_field("Title", title.into(), false);
    let changed = change_entry(database, uuid(20), version, at(now));
    assert_eq!(changed, Ok(true));
}

/// What every part of a version counts, by the numbers of the original.
#[test]
fn the_size_of_a_version_is_the_estimate_of_the_original() {
    let empty = EntryVersion::with_uuid(Uuid::ZERO);
    assert_eq!(estimated_size(&empty), 276);
    let with = |change: &dyn Fn(&mut EntryVersion)| {
        let mut version = empty.clone();
        change(&mut version);
        estimated_size(&version) - 276
    };
    // Two bytes for each character of the name and of the value.
    let field = |value: &str| with(&|v| v.set_field("Title", value.into(), true));
    assert_eq!(field(""), 40 + 10);
    assert_eq!(field("abc"), 40 + 10 + 6);
    assert_eq!(field("ä€"), 40 + 10 + 4);
    assert_eq!(field("😀"), 40 + 10 + 4, "two units of UTF-16");
    assert_eq!(
        with(&|v| {
            v.set_field("a", "b".into(), false);
            v.set_field("c", "d".into(), false);
        }),
        2 * 44
    );
    assert_eq!(
        with(&|v| v.set_attachment("ab", attachment("content"))),
        65 + 4 + 7
    );
    assert_eq!(
        with(&|v| v.auto_type = Some(AutoType::default())),
        0,
        "an empty auto-type"
    );
    let association = |window: Option<&str>| Association {
        window: window.map(Into::into),
        sequence: Some("xyz".into()),
        ..Association::default()
    };
    assert_eq!(
        with(&|v| {
            v.auto_type = Some(AutoType {
                default_sequence: Some("ab".into()),
                associations: vec![association(Some("w")), association(None)],
                ..AutoType::default()
            });
        }),
        4 + (24 + 2 + 6) + (24 + 6)
    );
    assert_eq!(with(&|v| v.override_url = Some("abc".into())), 6);
    // Each tag counts once.
    assert_eq!(
        with(&|v| v.tags = Some("ab; c;ab".into())),
        (8 + 4) + (8 + 2)
    );
    let item = |key: Option<&str>, value: Option<&str>| CustomDataItem {
        key: key.map(Into::into),
        value: value.map(Into::into),
        ..CustomDataItem::default()
    };
    assert_eq!(
        with(&|v| {
            v.custom_data = Some(CustomData {
                items: vec![item(Some("ab"), Some("c")), item(None, None)],
                ..CustomData::default()
            });
        }),
        (16 + 6) + 16
    );
    // Neither the times nor the icons nor the colours count.
    assert_eq!(
        with(&|v| {
            v.times = Some(crate::example::old_times());
            v.icon = 5.into();
            v.custom_icon = uuid(1).into();
            v.foreground = Some(keemesh_core::model::Colour::from_rgb([1, 2, 3]));
        }),
        0
    );
}

#[test]
fn a_change_keeps_as_many_versions_as_the_limit_says() {
    let mut database = with_history(&[("a", Some(-930)), ("b", Some(-920)), ("c", Some(-910))]);
    database.meta.history_max_items = 3.into();
    change(&mut database, "new", 0);
    assert_eq!(titles(&database), ["b", "c", "Example 20"]);

    database.meta.history_max_items = 1.into();
    change(&mut database, "newer", 1);
    assert_eq!(titles(&database), ["new"]);
    database.meta.history_max_items = 0.into();
    change(&mut database, "newest", 2);
    assert_eq!(titles(&database), [""; 0]);
    // No limit.
    database.meta.history_max_items = (-1).into();
    database.meta.history_max_size = (-1).into();
    for number in 0..40 {
        change(&mut database, &number.to_string(), 10 + number);
    }
    assert_eq!(titles(&database).len(), 40);
}

/// Absent limits have the default of the original, unreadable ones delete
/// nothing.
#[test]
fn limits_that_the_file_does_not_give() {
    for (limit, expected) in [
        (Value::Absent, 10),
        (Value::Unreadable("many".into()), 21),
        ((-7).into(), 21),
    ] {
        let mut database = database();
        database.meta.history_max_items = limit;
        for number in 0..20 {
            change(&mut database, &number.to_string(), number);
        }
        assert_eq!(titles(&database).len(), expected);
    }
}

/// The clock of another device ran ahead when it wrote the history. What this
/// one replaces afterwards is newer nevertheless and stays.
#[test]
fn versions_from_the_future_do_not_push_out_the_one_just_replaced() {
    let year = 365 * 86_400;
    let mut database = with_history(&[("a", Some(year)), ("b", Some(year + 1))]);
    database.meta.history_max_items = 2.into();
    change(&mut database, "new", 0);
    assert_eq!(titles(&database), ["b", "Example 20"]);
    change(&mut database, "newer", 60);
    assert_eq!(titles(&database), ["Example 20", "new"]);
    change(&mut database, "newest", 120);
    assert_eq!(titles(&database), ["new", "newer"]);

    // The same if the size is the limit.
    let mut database = with_history(&[("a", Some(year)), ("b", Some(year + 1))]);
    let size = estimated_size(current(&database, 20));
    database.meta.history_max_size = i64::try_from(size).unwrap().into();
    change(&mut database, "new", 0);
    assert_eq!(titles(&database), ["Example 20"]);
}

/// The version that a change replaces is the last to go, even if others have
/// later times that are possible, or if it has no time itself.
#[test]
fn the_version_just_replaced_is_the_last_to_go() {
    for time in [Some(-900), None] {
        let mut database = with_history(&[("a", Some(-10)), ("b", Some(-9000))]);
        let times = database.entry_mut(uuid(20)).unwrap().current.times.as_mut();
        times.unwrap().last_modified = time.map_or(Value::Absent, |time| at(time).into());
        database.meta.history_max_items = 1.into();
        change(&mut database, "new", 0);
        assert_eq!(titles(&database), ["Example 20"]);
    }
}

/// With new limits for all entries a version from the future counts as one
/// without a time.
#[test]
fn versions_from_the_future_go_first_under_new_limits() {
    let mut database = with_history(&[("a", Some(500)), ("b", Some(400)), ("c", Some(-9000))]);
    assert_eq!(set_history_limits(&mut database, Some(2), None, at(0)), 1);
    assert_eq!(titles(&database), ["b", "c"]);
    assert_eq!(set_history_limits(&mut database, Some(1), None, at(1)), 1);
    assert_eq!(titles(&database), ["c"]);
}

/// The time says how old a version is, not its place in the list.
#[test]
fn the_version_with_the_oldest_time_goes_first() {
    let mut database = with_history(&[("b", Some(-920)), ("a", Some(-930)), ("c", Some(-910))]);
    database.meta.history_max_items = 3.into();
    change(&mut database, "new", 0);
    assert_eq!(titles(&database), ["b", "c", "Example 20"]);

    // Also in a list that begins with the newest one.
    let mut database = with_history(&[("c", Some(-910)), ("b", Some(-920)), ("a", Some(-930))]);
    database.meta.history_max_items = 2.into();
    change(&mut database, "new", 0);
    assert_eq!(titles(&database), ["c", "Example 20"]);
}

#[test]
fn of_two_versions_with_the_same_time_the_first_goes() {
    let mut database = with_history(&[("a", Some(-910)), ("b", Some(-910)), ("c", Some(-910))]);
    database.meta.history_max_items = 3.into();
    change(&mut database, "new", 0);
    assert_eq!(titles(&database), ["b", "c", "Example 20"]);
}

/// A history, and the titles that are left of it.
type Case = (
    &'static [(&'static str, Option<i64>)],
    &'static [&'static str],
);

/// A version without a time is as old as the one in front of it.
#[test]
fn versions_without_a_time_go_in_their_turn() {
    let histories: [Case; 3] = [
        (
            &[("a", Some(-9000)), ("b", None), ("c", Some(-10))],
            &["b", "c", "Example 20"],
        ),
        (
            &[("a", None), ("b", Some(-9000)), ("c", Some(-10))],
            &["b", "c", "Example 20"],
        ),
        (
            &[("a", Some(-910)), ("b", None), ("c", Some(-9000))],
            &["a", "b", "Example 20"],
        ),
    ];
    for (history, expected) in histories {
        let mut database = with_history(history);
        database.meta.history_max_items = 3.into();
        change(&mut database, "new", 0);
        assert_eq!(titles(&database), expected);
    }

    // The version that was just added is the last to go, even if it has no
    // time itself.
    let mut database = with_history(&[("a", Some(-10))]);
    database.entry_mut(uuid(20)).unwrap().current.times = None;
    database.meta.history_max_items = 1.into();
    change(&mut database, "new", 0);
    assert_eq!(titles(&database), ["Example 20"]);
}

/// The newest earlier version stays even if it is larger than the limit. Only
/// a limit of zero says that there is to be no history.
#[test]
fn a_change_keeps_as_much_as_the_size_allows() {
    let history = [("aaa", Some(-30)), ("bb", Some(-20)), ("c", Some(-10))];
    let size = |title: &str| 276 + 40 + 10 + 2 * title.len() as i64;
    let last = estimated_size(current(&database(), 20));
    let last = i64::try_from(last).unwrap();
    for (maximum, expected) in [
        (size("aaa") + size("bb") + size("c") + last, 4),
        (size("aaa") + size("bb") + size("c") + last - 1, 3),
        (size("bb") + size("c") + last, 3),
        (size("bb") + size("c") + last - 1, 2),
        (last, 1),
        (last - 1, 1),
        (1, 1),
        (0, 0),
        (-1, 4),
        (i64::MAX, 4),
    ] {
        let mut database = with_history(&history);
        database.entry_mut(uuid(20)).unwrap().current.times = Some(Times {
            last_modified: at(-5).into(),
            ..Times::default()
        });
        database.meta.history_max_size = maximum.into();
        change(&mut database, "new", 0);
        let all = ["aaa", "bb", "c", "Example 20"];
        assert_eq!(titles(&database), all[4 - expected..], "{maximum}");
    }
    // The current version does not count.
    let mut database = with_history(&[]);
    database.meta.history_max_size = last.into();
    change(&mut database, &"large".repeat(1000), 0);
    assert_eq!(titles(&database), ["Example 20"]);
}

/// Number first, then size.
#[test]
fn both_limits_hold() {
    let history = [("a", Some(-990)), ("b", Some(-980)), ("c", Some(-970))];
    for (items, size, expected) in [
        // Two of the small versions and the last one do not fit.
        (3, 700, &["Example 20"][..]),
        (3, 100_000, &["b", "c", "Example 20"]),
        (1, 1, &["Example 20"]),
        (0, 1, &[]),
        (1, 0, &[]),
        (-1, 0, &[]),
        (0, -1, &[]),
    ] {
        let mut database = with_history(&history);
        database.meta.history_max_items = items.into();
        database.meta.history_max_size = size.into();
        change(&mut database, "new", 0);
        assert_eq!(titles(&database), expected, "{items} {size}");
    }
}

/// An attachment that alone is larger than the limit does not cost the old
/// password, whatever change it is.
#[test]
fn a_large_attachment_does_not_remove_the_version_before() {
    let mut database = with_history(&[("a", Some(-990))]);
    let mut version = current(&database, 20).clone();
    version.set_attachment("large", attachment(&"x".repeat(6 << 20)));
    version.set_field("Password", "first".into(), true);
    let change = |database: &mut Database, version: &EntryVersion, now| {
        let changed = change_entry(database, uuid(20), version.clone(), at(now));
        assert_eq!(changed, Ok(true));
    };
    change(&mut database, &version, 0);
    assert_eq!(titles(&database), ["a", "Example 20"]);
    let passwords = |database: &Database| {
        let versions = database.entry(uuid(20)).unwrap().earlier_versions().iter();
        let passwords = versions.map(|version| version.text("Password").to_owned());
        passwords.collect::<Vec<_>>()
    };
    version.set_field("Password", "second".into(), true);
    change(&mut database, &version, 10);
    assert_eq!(passwords(&database), ["first"]);
    version.set_field("Password", "third".into(), true);
    change(&mut database, &version, 20);
    assert_eq!(passwords(&database), ["second"]);
    let mut restored = database.clone();
    assert_eq!(
        restore_version(&mut restored, uuid(20), 0, at(30)),
        Ok(true)
    );
    assert_eq!(passwords(&restored), ["third"]);

    // The same for new limits. The user can still remove the version.
    let removed = set_history_limits(&mut database, Some(7), Some(1), at(40));
    assert_eq!(passwords(&database), ["second"]);
    assert_eq!(removed, 0);
    let removed = remove_versions(&mut database, uuid(20), |_| true, at(50));
    assert_eq!(removed, Ok(1));
}

/// Only what is changed is shortened, whatever change it is. Reading and
/// moving are none.
#[test]
fn only_a_changed_entry_is_shortened() {
    let history: Vec<(&str, Option<i64>)> = vec![("x", Some(-5)); 12];
    let mut database = with_history(&history);
    let other = database.entry(uuid(20)).unwrap().history.clone();
    database.entry_mut(uuid(30)).unwrap().history = other;
    assert_eq!(
        move_to(&mut database, uuid(20), uuid(4), None, at(0)),
        Ok(true)
    );
    assert_eq!(titles(&database).len(), 12);
    let versions = |database: &Database, number| {
        let entry = database.entry(uuid(number)).unwrap();
        entry.earlier_versions().len()
    };
    let mut other = database.clone();
    assert_eq!(restore_version(&mut other, uuid(20), 0, at(1)), Ok(true));
    assert_eq!(versions(&other, 20), 10);
    // The one that was chosen, and one more that is beyond the limit.
    let first = std::cell::Cell::new(true);
    let is_first = |_: &EntryVersion| first.replace(false);
    assert_eq!(
        remove_versions(&mut other, uuid(30), is_first, at(1)),
        Ok(2)
    );
    assert_eq!(versions(&other, 30), 10);

    change(&mut database, "new", 2);
    assert_eq!(versions(&database, 20), 10);
    assert_eq!(versions(&database, 30), 12);
}

#[test]
fn new_limits_hold_for_all_entries_at_once() {
    let mut database = with_history(&[("a", Some(-30)), ("b", Some(-20)), ("c", Some(-10))]);
    database.meta.settings_changed = at(50).into();
    let before = database.clone();
    // The defaults, which hold already.
    let removed = set_history_limits(&mut database, Some(10), Some(6 << 20), at(0));
    assert_eq!(removed, 0);
    assert!(database == before);

    let removed = set_history_limits(&mut database, Some(1), Some(6 << 20), at(0));
    assert_eq!(removed, 2);
    assert_eq!(titles(&database), ["c"]);
    assert_eq!(database.meta.history_max_items, 1.into());
    assert_eq!(database.meta.history_max_size, Value::Absent);
    assert_eq!(database.meta.settings_changed.get(), Some(at(51)));
    for number in [10, 11, 12, 20, 21, 30, 40] {
        assert_eq!(times(&database, number), times(&before, number));
        assert_eq!(current(&database, number), current(&before, number));
    }

    let removed = set_history_limits(&mut database, None, Some(0), at(100));
    assert_eq!(removed, 7, "one version of each entry");
    assert_eq!(database.meta.history_max_items, (-1).into());
    assert_eq!(database.meta.history_max_size, 0.into());
    let removed = set_history_limits(&mut database, Some(u64::MAX), Some(u64::MAX), at(200));
    assert_eq!(removed, 0);
    assert_eq!(database.meta.history_max_items, i32::MAX.into());
    assert_eq!(database.meta.history_max_size, i64::MAX.into());
    let time = database.meta.settings_changed.get();
    set_history_limits(&mut database, Some(u64::MAX), Some(u64::MAX), at(300));
    assert_eq!(database.meta.settings_changed.get(), time);
}

/// What nobody can read stays if the user leaves the setting as it is.
#[test]
fn an_unreadable_limit_stays_until_it_is_replaced() {
    let mut database = database();
    database.meta.history_max_items = Value::Unreadable("many".into());
    let before = database.clone();
    set_history_limits(&mut database, None, Some(6 << 20), at(0));
    assert!(database == before);
    set_history_limits(&mut database, None, None, at(0));
    let unreadable = Value::Unreadable("many".into());
    assert_eq!(database.meta.history_max_items, unreadable);
    set_history_limits(&mut database, Some(5), None, at(0));
    assert_eq!(database.meta.history_max_items, 5.into());
}

/// What else a file has in the history is not a version.
#[test]
fn an_empty_history_keeps_what_nobody_knows() {
    let history = "<History><New>unknown</New><Entry></Entry></History>";
    let (mut database, _) = crate::doc::read(&crate::doc::with_entry(history)).unwrap();
    assert_eq!(set_history_limits(&mut database, Some(0), None, at(0)), 1);
    let written = crate::doc::write(&database);
    let entry = crate::doc::entry_of(&written);
    assert_eq!(entry, "<History><New>unknown</New></History>");
}

/// Times that no clock gives.
#[test]
fn versions_with_extreme_times() {
    let time = |seconds| Times {
        last_modified: Time::from_seconds(seconds).into(),
        ..Times::default()
    };
    let mut database = with_history(&[("a", None), ("b", None), ("c", None)]);
    let entry = database.entry_mut(uuid(20)).unwrap();
    let versions = &mut entry.history.as_mut().unwrap().versions;
    for (version, seconds) in versions.iter_mut().zip([i64::MAX, 0, i64::MIN]) {
        version.times = Some(time(seconds));
    }
    entry.current.times = Some(time(i64::MAX));
    database.meta.history_max_items = 2.into();
    change(&mut database, "new", 0);
    assert_eq!(titles(&database), ["a", "Example 20"]);
}
