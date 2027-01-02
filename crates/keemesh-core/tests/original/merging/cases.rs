//! What the original makes of single changes on two devices, written out
//! (TEST-12). In every case the expected result stands here and does not come
//! from this program.

mod icons_and_settings;

use keemesh_core::{
    edit::{
        GroupProperties, add_entry, add_group, change_entry, change_group, delete_permanently,
        move_to, new_entry, set_name,
    },
    kdbx::Limits,
    merge::merge,
    model::{Database, EntryVersion, Time, Value},
    xml,
};

use crate::{
    example::{at, current, database, entries_of, file, groups_of, times, uuid},
    random::without_limits,
    support::{default_key, unlock},
    tool::Original,
};

/// The two directions: the original merges the version of the second device
/// into that of the first one, and the other way round.
fn both_ways(original: &Original, one: &Database, other: &Database) -> [Database; 2] {
    [(one, other), (other, one)].map(|(target, source)| {
        let made = original.merge(&file(target), &file(source), &default_key());
        let (made, _) = made.unwrap();
        let (file, _) = unlock(&made.data, &default_key()).unwrap();
        xml::read(&file.payload, &Limits::DESKTOP).unwrap().0
    })
}

fn ours(one: &Database, other: &Database) -> Database {
    merge(one, other).unwrap().database
}

fn seconds(time: &Value<Time>) -> i64 {
    time.get().unwrap().seconds() - at(0).seconds()
}

fn modified(database: &Database, object: u8) -> i64 {
    seconds(&times(database, object).last_modified)
}

fn title(version: &EntryVersion) -> &str {
    version.field("Title").unwrap().value.expose()
}

/// The titles of all versions of an entry with their times, the current one
/// last.
fn titles(database: &Database, entry: u8) -> Vec<(i64, String)> {
    let entry = database.entry(uuid(entry)).unwrap();
    let versions = entry.earlier_versions().iter().chain([&entry.current]);
    let versions = versions.map(|version| {
        let times = version.times.as_ref().unwrap();
        (seconds(&times.last_modified), title(version).to_owned())
    });
    versions.collect()
}

fn named(versions: &[(i64, &str)]) -> Vec<(i64, String)> {
    let versions = versions.iter();
    versions
        .map(|(time, title)| (*time, (*title).into()))
        .collect()
}

/// The record of a deleted object.
fn deleted(database: &Database, object: u8) -> Option<i64> {
    let mut records = database.deleted_objects.iter().flat_map(|all| &all.objects);
    let record = records.find(|record| record.uuid == uuid(object))?;
    Some(seconds(&record.deleted))
}

fn is_there(database: &Database, object: u8) -> bool {
    database.group(uuid(object)).is_some() || database.entry(uuid(object)).is_some()
}

/// One device after the other changes the same old version.
struct Devices {
    one: Database,
    other: Database,
}

impl Devices {
    fn new(old: Database) -> Self {
        let old = without_limits(old);
        Self {
            one: old.clone(),
            other: old,
        }
    }
}

pub(super) fn set_title(database: &mut Database, entry: u8, title: &str, now: i64) {
    let mut version = current(database, entry).clone();
    version.set_field("Title", title.into(), false);
    assert!(change_entry(database, uuid(entry), version, at(now)).unwrap());
}

pub(super) fn set_group_name(database: &mut Database, group: u8, name: &str, now: i64) {
    let known = database.group(uuid(group)).unwrap();
    let mut properties = GroupProperties::of(known).unwrap();
    properties.name = name.into();
    assert!(change_group(database, uuid(group), &properties, at(now)).unwrap());
}

#[test]
fn changes_of_entries_and_groups() {
    let Some(original) = Original::find() else {
        return;
    };
    let mut devices = Devices::new(database());
    let Devices { one, other } = &mut devices;
    let mut new = new_entry(one).unwrap();
    new.set_field("Title", "New".into(), false);
    let new = add_entry(one, uuid(5), new, at(1)).unwrap();
    let properties = GroupProperties {
        name: "New".into(),
        ..GroupProperties::default()
    };
    let new_group = add_group(other, uuid(4), &properties, at(2)).unwrap();
    set_title(one, 10, "One", 10);
    set_title(other, 11, "Other", 10);
    set_title(one, 12, "One", 10);
    set_title(other, 12, "Other", 20);
    set_title(one, 20, "One 1", 10);
    set_title(one, 20, "One 2", 30);
    set_title(other, 20, "Other 1", 20);
    set_title(other, 20, "Other 2", 40);
    set_group_name(one, 2, "One", 10);
    set_group_name(one, 3, "One", 10);
    set_group_name(other, 3, "Other", 20);

    let all = both_ways(&original, one, other);
    for found in all.iter().chain([&ours(one, other)]) {
        assert_eq!(entries_of(found, 5), [new]);
        assert_eq!(groups_of(found, 4), [new_group]);
        let old = [(-950, "Earlier 10"), (-900, "Example 10")];
        assert_eq!(titles(found, 10), named(&[old[0], old[1], (10, "One")]));
        let old = [(-950, "Earlier 11"), (-900, "Example 11")];
        assert_eq!(titles(found, 11), named(&[old[0], old[1], (10, "Other")]));
        // The older change is the last one of the earlier versions.
        let old = [(-950, "Earlier 12"), (-900, "Example 12")];
        let expected = [old[0], old[1], (10, "One"), (20, "Other")];
        assert_eq!(titles(found, 12), named(&expected));
        // The versions of both devices, in the order of their times.
        let expected = [
            (-950, "Earlier 20"),
            (-900, "Example 20"),
            (10, "One 1"),
            (20, "Other 1"),
            (30, "One 2"),
            (40, "Other 2"),
        ];
        assert_eq!(titles(found, 20), named(&expected));
        assert_eq!(found.group(uuid(2)).unwrap().name(), "One");
        // A group has no earlier versions.
        assert_eq!(found.group(uuid(3)).unwrap().name(), "Other");
        assert_eq!(modified(found, 3), 20);
        assert_eq!(
            found
                .deleted_objects
                .iter()
                .flat_map(|all| &all.objects)
                .count(),
            0
        );
    }
}

#[test]
fn changes_in_the_same_second() {
    let Some(original) = Original::find() else {
        return;
    };
    let mut devices = Devices::new(database());
    let Devices { one, other } = &mut devices;
    for (device, name) in [(&mut *one, "One"), (&mut *other, "Other")] {
        set_title(device, 10, name, 10);
        set_group_name(device, 5, name, 10);
        // Later changes are not made in the same second.
        set_title(device, 11, name, 10);
        set_title(
            device,
            11,
            &format!("{name} later"),
            if name == "One" { 20 } else { 30 },
        );
        set_name(device, name, at(10)).unwrap();
    }
    move_to(one, uuid(20), uuid(4), None, at(10)).unwrap();
    move_to(other, uuid(20), uuid(5), None, at(10)).unwrap();

    let old = |entry: u8| {
        [
            (-950, format!("Earlier {entry}")),
            (-900, format!("Example {entry}")),
        ]
    };
    let with = |entry: u8, new: &[(i64, &str)]| [old(entry).to_vec(), named(new)].concat();
    let found = both_ways(&original, one, other);
    for (found, target, source, place) in [
        (&found[0], "One", "Other", 4),
        (&found[1], "Other", "One", 5),
    ] {
        // The source counts as the newer one, and the other version is gone.
        assert_eq!(titles(found, 10), with(10, &[(10, source)]));
        assert_eq!(found.group(uuid(5)).unwrap().name(), source);
        // Of the earlier versions, only that of the target stays.
        let expected = [(10, target), (20, "One later"), (30, "Other later")];
        assert_eq!(titles(found, 11), with(11, &expected));
        // With places and settings each side keeps its own one.
        assert_eq!(
            entries_of(found, place).len(),
            if place == 4 { 2 } else { 1 }
        );
        assert!(entries_of(found, place).contains(&uuid(20)));
        assert_eq!(found.meta.name.as_ref().unwrap().expose(), target);
    }

    // This program keeps both versions, whoever is in sync first. What has no
    // history is as at the target, and it is the other side here (SYNC-22).
    for (found, name, place) in [(ours(one, other), "Other", 5), (ours(other, one), "One", 4)] {
        let titles_of = |entry| {
            let mut titles = titles(&found, entry);
            titles.sort();
            titles
        };
        assert_eq!(titles_of(10), with(10, &[(10, "One"), (10, "Other")]));
        let expected = [
            (10, "One"),
            (10, "Other"),
            (20, "One later"),
            (30, "Other later"),
        ];
        assert_eq!(titles_of(11), with(11, &expected));
        assert_eq!(found.group(uuid(5)).unwrap().name(), name);
        assert!(entries_of(&found, place).contains(&uuid(20)));
        assert_eq!(found.meta.name.as_ref().unwrap().expose(), name);
    }
    let current_of = |found: &Database| current(found, 10).clone();
    assert_eq!(current_of(&ours(one, other)), current_of(&ours(other, one)));
}

#[test]
fn moves() {
    let Some(original) = Original::find() else {
        return;
    };
    let mut devices = Devices::new(database());
    let Devices { one, other } = &mut devices;
    // Moved on one device, changed on the other one.
    move_to(one, uuid(10), uuid(5), None, at(10)).unwrap();
    set_title(other, 10, "Other", 5);
    // Moved on both.
    move_to(one, uuid(11), uuid(5), None, at(10)).unwrap();
    move_to(other, uuid(11), uuid(4), None, at(20)).unwrap();
    move_to(one, uuid(3), uuid(1), None, at(30)).unwrap();
    move_to(other, uuid(3), uuid(5), None, at(20)).unwrap();
    // Into each other.
    move_to(one, uuid(2), uuid(4), None, at(40)).unwrap();
    move_to(other, uuid(4), uuid(2), None, at(50)).unwrap();

    let found = both_ways(&original, one, other);
    for found in found.iter().chain([&ours(one, other)]) {
        assert_eq!(entries_of(found, 5), [uuid(10)]);
        let expected = [(-950, "Earlier 10"), (-900, "Example 10"), (5, "Other")];
        assert_eq!(titles(found, 10), named(&expected));
        assert_eq!(seconds(&times(found, 10).location_changed), 10);
        assert!(entries_of(found, 4).contains(&uuid(11)));
        assert!(groups_of(found, 1).contains(&uuid(3)));
    }
    // Each side keeps its tree in the original. This program takes the newer
    // move on both.
    assert_eq!(groups_of(&found[0], 4), [uuid(2)]);
    assert_eq!(groups_of(&found[1], 2), [uuid(4)]);
    assert_eq!(groups_of(&ours(one, other), 2), [uuid(4)]);
    assert_eq!(groups_of(&ours(other, one), 2), [uuid(4)]);
}

#[test]
fn deletions() {
    let Some(original) = Original::find() else {
        return;
    };
    let mut devices = Devices::new(database());
    let Devices { one, other } = &mut devices;
    for entry in [10, 11, 12, 20, 40] {
        delete_permanently(one, uuid(entry), at(30)).unwrap();
    }
    // 10 is as it was. The others were changed or moved on the other device.
    set_title(other, 11, "Before", 29);
    set_title(other, 12, "Same second", 30);
    set_title(other, 20, "After", 31);
    move_to(other, uuid(40), uuid(5), None, at(31)).unwrap();
    // A group with the group 3 in it. Its content has not changed.
    delete_permanently(one, uuid(2), at(40)).unwrap();
    set_group_name(other, 2, "After", 50);

    let found = both_ways(&original, one, other);
    let own = ours(one, other);
    for found in found.iter().chain([&own]) {
        for entry in [10, 11] {
            assert!(!is_there(found, entry));
            assert_eq!(deleted(found, entry), Some(30));
        }
        assert_eq!(title(current(found, 12)), "Same second");
        assert_eq!(title(current(found, 20)), "After");
        assert_eq!(modified(found, 20), 31);
        assert_eq!(found.group(uuid(2)).unwrap().name(), "After");
        for object in [12, 20, 2] {
            assert_eq!(deleted(found, object), None);
        }
    }
    for found in &found {
        assert_eq!(modified(found, 12), 30);
        // The original does not look at moves and not at the group.
        for (object, time) in [(40, 30), (21, 40), (3, 40), (30, 40)] {
            assert!(!is_there(found, object));
            assert_eq!(deleted(found, object), Some(time));
        }
    }
    // The time of what comes back is later than the deletion.
    assert_eq!(modified(&own, 12), 31);
    assert_eq!(modified(&own, 40), 31);
    for object in [40, 21, 3, 30] {
        assert!(is_there(&own, object));
        assert_eq!(deleted(&own, object), None);
    }
}

/// The clock of a device is behind: the version that it has got from another one
/// is newer than what it has made of it.
#[test]
fn a_clock_that_is_behind() {
    let Some(original) = Original::find() else {
        return;
    };
    let mut devices = Devices::new(database());
    let Devices { one, other } = &mut devices;
    set_title(one, 10, "New", 50);
    let entry = one.entry(uuid(10)).unwrap().clone();
    let old = other.entry_mut(uuid(10)).unwrap();
    let mut own = entry.current.clone();
    own.set_field("Title", "Behind".into(), false);
    own.times.as_mut().unwrap().last_modified = at(20).into();
    let history = old.history.as_mut().unwrap();
    history.versions = entry
        .versions()
        .skip(1)
        .chain([&entry.current])
        .cloned()
        .collect();
    old.current = own;

    let all = [
        (-950, "Earlier 10"),
        (-900, "Example 10"),
        (20, "Behind"),
        (50, "New"),
    ];
    for found in both_ways(&original, one, other) {
        // The original has the current version in the history as well.
        assert_eq!(titles(&found, 10), named(&[&all[..], &all[3..]].concat()));
    }
    assert_eq!(titles(&ours(one, other), 10), named(&all));
}
