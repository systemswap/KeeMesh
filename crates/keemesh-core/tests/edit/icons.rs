//! Custom icons (ICON-12, ICON-20 to ICON-24).

use std::sync::Arc;

use keemesh_core::{
    edit::{
        GroupProperties, IconUses, MAX_ICON_NAME, add_icon, change_entry, change_group,
        delete_icons, icon_uses, new_entry, remove_unused_icons, rename_icon, replace_icon_image,
    },
    error::EditProblem,
    merge::merge,
    model::{
        CustomIcon, CustomIcons, Database, DeletedObject, DeletedObjects, Time, Unknown, Uuid,
        Value,
    },
    secret::SecretBytes,
};

use crate::example::{at, current, database, problem, records, uuid};

fn image(content: &str) -> SecretBytes {
    SecretBytes::from(content.as_bytes().to_vec())
}

fn icon(number: u8) -> CustomIcon {
    CustomIcon {
        uuid: Some(uuid(number)),
        data: Arc::new(image("image")).into(),
        name: Some("name".into()),
        last_modified: at(-100).into(),
        ..CustomIcon::default()
    }
}

/// The example with the icons 201 to 204. 201 is used by the group 2 and the
/// entry 20 and by an earlier version of the entry 21, 202 by the entry 10,
/// 203 only by an earlier version of the entry 40, and 204 by nothing.
fn with_icons() -> Database {
    let mut database = database();
    database.meta.custom_icons = Some(CustomIcons {
        icons: [201, 202, 203, 204].map(icon).to_vec(),
        ..CustomIcons::default()
    });
    database.group_mut(uuid(2)).unwrap().custom_icon = uuid(201).into();
    let mut set = |entry, icon, is_earlier| {
        let entry = database.entry_mut(uuid(entry)).unwrap();
        let version = if is_earlier {
            &mut entry.history.as_mut().unwrap().versions[0]
        } else {
            &mut entry.current
        };
        version.custom_icon = uuid(icon).into();
    };
    set(20, 201, false);
    set(21, 201, true);
    set(10, 202, false);
    set(40, 203, true);
    database
}

fn icons(database: &Database) -> Vec<Uuid> {
    let icons = database.meta.custom_icons.iter().flat_map(|all| &all.icons);
    icons.filter_map(|icon| icon.uuid).collect()
}

/// Every reference to a custom icon, in the order of the tree.
fn references(database: &Database) -> Vec<Uuid> {
    let mut out = Vec::new();
    for group in database.groups() {
        out.extend(group.custom_icon());
        for entry in &group.entries {
            out.extend(entry.current.custom_icon());
            let versions = entry.earlier_versions().iter();
            out.extend(versions.filter_map(|version| version.custom_icon()));
        }
    }
    out
}

/// The database without the uses of these icons.
fn without_references(database: &Database, icons: &[u8]) -> Database {
    let mut database = database.clone();
    let clear = |reference: &mut Value<Uuid>| {
        if icons
            .iter()
            .any(|icon| reference.get() == Some(uuid(*icon)))
        {
            *reference = Value::Absent;
        }
    };
    for number in [1, 2, 3, 4, 5] {
        clear(&mut database.group_mut(uuid(number)).unwrap().custom_icon);
    }
    for number in [10, 11, 12, 20, 21, 30, 40] {
        let entry = database.entry_mut(uuid(number)).unwrap();
        clear(&mut entry.current.custom_icon);
        clear(&mut entry.history.as_mut().unwrap().versions[0].custom_icon);
    }
    database
}

#[test]
fn a_new_icon_is_there_and_used_nowhere() {
    let mut database = database();
    let before = database.clone();
    let first = add_icon(&mut database, image("one"), "", at(0)).unwrap();
    let second = add_icon(&mut database, image("one"), "ä😀", at(1)).unwrap();
    assert_ne!(first, second);
    assert_eq!(icons(&database), [first, second]);
    let expected = CustomIcon {
        uuid: Some(second),
        data: Arc::new(image("one")).into(),
        name: Some("ä😀".into()),
        last_modified: at(1).into(),
        ..CustomIcon::default()
    };
    assert_eq!(*database.meta.custom_icon(second).unwrap(), expected);
    let uses = icon_uses(&database).unwrap();
    assert_eq!(uses.len(), 2);
    assert!(uses.values().all(IconUses::is_unused));
    database.meta.custom_icons = None;
    assert!(database == before);
}

/// 64 characters, whatever they need as bytes, and no control characters.
#[test]
fn names_of_icons() {
    assert_eq!(MAX_ICON_NAME, 64);
    let mut database = with_icons();
    let longest = "😀".repeat(64);
    let renamed = rename_icon(&mut database, uuid(201), &longest, at(0));
    assert_eq!(renamed, Ok(true));
    let before = database.clone();
    let too_long = "a".repeat(65);
    for name in [
        too_long.as_str(),
        "a\nb",
        "\t",
        "a\u{7F}",
        "\u{85}",
        "\0",
        "\u{FFFE}",
    ] {
        let expected = problem(EditProblem::IconName);
        let renamed = rename_icon(&mut database, uuid(201), name, at(0));
        assert_eq!(renamed, expected, "{name:?}");
        let expected = problem(EditProblem::IconName);
        let added = add_icon(&mut database, image("x"), name, at(0));
        assert_eq!(added, expected, "{name:?}");
    }
    assert!(database == before);
}

#[test]
fn a_new_name_changes_only_the_icon() {
    let mut database = with_icons();
    let before = database.clone();
    assert_eq!(
        rename_icon(&mut database, uuid(202), "name", at(0)),
        Ok(false)
    );
    assert!(database == before);
    assert_eq!(
        rename_icon(&mut database, uuid(202), "new", at(0)),
        Ok(true)
    );
    assert_eq!(
        rename_icon(&mut database, uuid(202), "newer", at(0)),
        Ok(true)
    );
    let mut expected = before;
    let icons = expected.meta.custom_icons.as_mut().unwrap();
    icons.icons[1].name = Some("newer".into());
    icons.icons[1].last_modified = at(1).into();
    assert!(database == expected);

    // An icon without a name has an empty one.
    let icons = database.meta.custom_icons.as_mut().unwrap();
    icons.icons[1].name = None;
    assert_eq!(rename_icon(&mut database, uuid(202), "", at(0)), Ok(false));
    let missing = problem(EditProblem::UnknownObject);
    assert_eq!(rename_icon(&mut database, uuid(10), "new", at(0)), missing);
}

/// The new image is shown wherever the icon is used.
#[test]
fn a_new_image_keeps_the_identifier() {
    let mut database = with_icons();
    let before = database.clone();
    let same = replace_icon_image(&mut database, uuid(201), image("image"), at(0));
    assert_eq!(same, Ok(false));
    assert!(database == before);
    for (content, now, expected) in [("new", -9999, -99), ("newer", 0, 0)] {
        let replaced = replace_icon_image(&mut database, uuid(201), image(content), at(now));
        assert_eq!(replaced, Ok(true));
        let icon = database.meta.custom_icon(uuid(201)).unwrap();
        assert_eq!(**icon.data.known().unwrap(), image(content));
        assert_eq!(icon.last_modified, at(expected).into());
        assert_eq!(icon.name, Some("name".into()));
    }
    assert_eq!(references(&database), references(&before));
    let missing = replace_icon_image(&mut database, uuid(209), image("new"), at(0));
    assert_eq!(missing, problem(EditProblem::UnknownObject));
    // An image that nobody could read can be replaced.
    let icons = database.meta.custom_icons.as_mut().unwrap();
    icons.icons[0].data = Value::Unreadable("?".into());
    let replaced = replace_icon_image(&mut database, uuid(201), image("new"), at(0));
    assert_eq!(replaced, Ok(true));
}

#[test]
fn uses_are_counted_by_kind() {
    let mut database = with_icons();
    let uses = |database: &Database, number| icon_uses(database).unwrap()[&uuid(number)];
    let expected = |groups, entries, earlier_versions| IconUses {
        groups,
        entries,
        earlier_versions,
    };
    assert_eq!(uses(&database, 201), expected(1, 1, 1));
    assert_eq!(uses(&database, 202), expected(0, 1, 0));
    assert_eq!(uses(&database, 203), expected(0, 0, 1));
    assert!(!uses(&database, 203).is_unused());
    assert_eq!(uses(&database, 204), expected(0, 0, 0));
    database.root.custom_icon = uuid(201).into();
    database.entry_mut(uuid(30)).unwrap().current.custom_icon = uuid(209).into();
    assert_eq!(uses(&database, 201), expected(2, 1, 1));
    let all = icon_uses(&database).unwrap();
    assert_eq!(all.len(), 4, "a missing icon is none of the database");
}

/// Everything that had the icon shows its built-in one again. No time and no
/// history says that an entry has changed.
#[test]
fn a_deleted_icon_is_used_nowhere_any_more() {
    let mut database = with_icons();
    let before = database.clone();
    let deleted = delete_icons(&mut database, &[uuid(201)], None, at(0));
    assert_eq!(deleted, Ok(()));
    let mut expected = without_references(&before, &[201]);
    let icons = expected.meta.custom_icons.as_mut().unwrap();
    icons.icons.remove(0);
    expected.deleted_objects = Some(DeletedObjects {
        objects: vec![DeletedObject {
            uuid: uuid(201),
            deleted: at(0).into(),
            unknown: Unknown::default(),
        }],
        ..DeletedObjects::default()
    });
    assert!(database == expected);
    let group = database.group(uuid(2)).unwrap();
    assert_eq!(group.icon, before.group(uuid(2)).unwrap().icon);
}

#[test]
fn a_deleted_icon_can_be_replaced_by_another_one() {
    let mut database = with_icons();
    let before = references(&database);
    let unwanted = [uuid(203), uuid(201), uuid(203)];
    let deleted = delete_icons(&mut database, &unwanted, Some(uuid(204)), at(-500));
    assert_eq!(deleted, Ok(()));
    assert_eq!(icons(&database), [uuid(202), uuid(204)]);
    let expected: Vec<Uuid> = before
        .into_iter()
        .map(|icon| {
            if unwanted.contains(&icon) {
                uuid(204)
            } else {
                icon
            }
        })
        .collect();
    assert_eq!(references(&database), expected);
    // Later than the last change of the icon.
    let time = Some(at(-99));
    let expected = [(uuid(201), time), (uuid(203), time)];
    assert_eq!(records(&database), expected);
}

/// Another device was ahead with its clock when it gave the icon to an entry.
/// This device knows that and deletes the icon all the same. An older record
/// would look as if somebody had chosen the icon after the deletion, and the
/// next merge with an old state would bring it back (SYNC-19a).
#[test]
fn a_deleted_icon_has_a_record_after_its_last_use() {
    type Use = fn(&mut Database) -> &mut Value<Time>;
    let uses: [(u8, Use); 3] = [
        (202, |own| {
            let entry = own.entry_mut(uuid(10)).unwrap();
            &mut entry.current.times.as_mut().unwrap().last_modified
        }),
        (203, |own| {
            let entry = own.entry_mut(uuid(40)).unwrap();
            let version = &mut entry.history.as_mut().unwrap().versions[0];
            &mut version.times.as_mut().unwrap().last_modified
        }),
        (201, |own| {
            let group = own.group_mut(uuid(2)).unwrap();
            &mut group.times.as_mut().unwrap().last_modified
        }),
    ];
    for (icon, last_modified) in uses {
        let mut database = with_icons();
        *last_modified(&mut database) = at(50).into();
        let before = database.clone();
        delete_icons(&mut database, &[uuid(icon)], None, at(0)).unwrap();
        assert_eq!(records(&database), [(uuid(icon), Some(at(51)))]);
        for (local, remote) in [(&database, &before), (&before, &database)] {
            let merged = merge(local, remote).unwrap().database;
            assert!(!icons(&merged).contains(&uuid(icon)));
            assert!(merged == database);
        }
    }
}

#[test]
fn icons_that_cannot_be_deleted() {
    let mut database = with_icons();
    let before = database.clone();
    let unknown = EditProblem::UnknownObject;
    for (icons, replacement) in [
        (vec![209], None),
        (vec![201, 209], None),
        (vec![10], None),
        (vec![201], Some(209)),
        (vec![201], Some(10)),
        (vec![201, 202], Some(202)),
    ] {
        let icons: Vec<Uuid> = icons.into_iter().map(uuid).collect();
        let replacement = replacement.map(uuid);
        let deleted = delete_icons(&mut database, &icons, replacement, at(0));
        assert_eq!(deleted, problem(unknown));
    }
    assert!(database == before);
    // No icon at all is nothing to do.
    assert_eq!(delete_icons(&mut database, &[], None, at(0)), Ok(()));
    assert!(database == before);

    // The record of an icon would delete an entry with the same identifier.
    let icons = database.meta.custom_icons.as_mut().unwrap();
    icons.icons[3].uuid = Some(uuid(10));
    let before = database.clone();
    let deleted = delete_icons(&mut database, &[uuid(10)], None, at(0));
    assert_eq!(deleted, problem(EditProblem::RepeatedIdentifier));
    let removed = remove_unused_icons(&mut database, at(0));
    assert_eq!(removed, problem(EditProblem::RepeatedIdentifier));
    assert!(database == before);
}

/// Two icons with the same identifier: nothing refers to one of them alone,
/// so both go.
#[test]
fn a_repeated_icon_goes_as_a_whole() {
    let mut database = with_icons();
    let all = database.meta.custom_icons.as_mut().unwrap();
    all.icons.push(CustomIcon {
        last_modified: at(900).into(),
        ..icon(201)
    });
    let deleted = delete_icons(&mut database, &[uuid(201)], None, at(0));
    assert_eq!(deleted, Ok(()));
    assert_eq!(icons(&database), [202, 203, 204].map(uuid));
    assert_eq!(records(&database), [(uuid(201), Some(at(901)))]);
}

#[test]
fn unused_icons_can_be_removed_at_once() {
    let mut database = with_icons();
    let all = database.meta.custom_icons.as_mut().unwrap();
    // Without an identifier nobody can say whether it is used.
    all.icons.push(CustomIcon {
        uuid: None,
        ..icon(0)
    });
    all.icons.push(icon(205));
    let mut expected = database.clone();
    assert_eq!(remove_unused_icons(&mut database, at(0)), Ok(2));
    assert_eq!(icons(&database), [201, 202, 203].map(uuid));
    let time = Some(at(0));
    assert_eq!(records(&database), [(uuid(204), time), (uuid(205), time)]);
    let icons = expected.meta.custom_icons.as_mut().unwrap();
    icons
        .icons
        .retain(|icon| ![Some(uuid(204)), Some(uuid(205))].contains(&icon.uuid));
    assert_eq!(icons.icons.len(), 4);
    expected.deleted_objects = database.deleted_objects.clone();
    assert!(database == expected);
    let before = database.clone();
    assert_eq!(remove_unused_icons(&mut database, at(0)), Ok(0));
    assert!(database == before);
}

/// Another device can have deleted the icon while the entry was edited. The
/// edit counts more than the icon.
#[test]
fn a_new_reference_to_a_missing_icon_is_left_out() {
    let mut database = with_icons();
    let mut version = current(&database, 11).clone();
    version.custom_icon = uuid(209).into();
    version.set_field("Title", "new".into(), false);
    assert_eq!(
        change_entry(&mut database, uuid(11), version, at(0)),
        Ok(true)
    );
    let version = current(&database, 11);
    assert_eq!((version.title(), version.custom_icon()), ("new", None));

    let mut properties = GroupProperties::of(database.group(uuid(4)).unwrap()).unwrap();
    properties.custom_icon = Some(uuid(209));
    let changed = change_group(&mut database, uuid(4), &properties, at(0));
    assert_eq!(changed, Ok(false), "nothing is left of the change");
    properties.custom_icon = Some(uuid(204));
    let changed = change_group(&mut database, uuid(4), &properties, at(0));
    assert_eq!(changed, Ok(true));
    let group = database.group(uuid(4)).unwrap();
    assert_eq!(group.custom_icon(), Some(uuid(204)));
    properties.custom_icon = None;
    let changed = change_group(&mut database, uuid(4), &properties, at(0));
    assert_eq!(changed, Ok(true));
    assert_eq!(database.group(uuid(4)).unwrap().custom_icon(), None);

    // One that is missing in the file already is not touched.
    let entry = database.entry_mut(uuid(12)).unwrap();
    entry.current.custom_icon = uuid(209).into();
    let mut version = entry.current.clone();
    version.set_field("Title", "new".into(), false);
    assert_eq!(
        change_entry(&mut database, uuid(12), version, at(0)),
        Ok(true)
    );
    assert_eq!(current(&database, 12).custom_icon(), Some(uuid(209)));
    let mut version = new_entry(&database).unwrap();
    version.custom_icon = uuid(204).into();
    let added = keemesh_core::edit::add_entry(&mut database, uuid(1), version, at(0)).unwrap();
    let entry = database.entry(added).unwrap();
    assert_eq!(entry.current.custom_icon(), Some(uuid(204)));
}
