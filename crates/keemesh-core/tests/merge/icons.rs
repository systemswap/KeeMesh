//! The custom icons of both sides, and what refers to them (SYNC-19,
//! SYNC-19a).

use std::sync::Arc;

use keemesh_core::{
    edit::{change_entry, delete_icons, replace_icon_image},
    merge::{Conflict, Log, Side, Subject, merge},
    model::{CustomIcon, CustomIcons, Database, EntryVersion, Uuid, Value},
    secret::SecretBytes,
};

use crate::{
    checks::{changed, merged, seconds},
    example::{at, current, database, records, uuid},
};

fn icon(number: u8, image: &str) -> CustomIcon {
    CustomIcon {
        uuid: Some(uuid(number)),
        data: Arc::new(SecretBytes::from(image.as_bytes().to_vec())).into(),
        last_modified: at(-100).into(),
        ..CustomIcon::default()
    }
}

/// The example with the icons 201 and 202. The entry 10 and the group 2 have
/// the first one, in the entry 11 an earlier version has it.
fn with_icons() -> Database {
    let mut database = database();
    database.meta.custom_icons = Some(CustomIcons {
        icons: vec![icon(201, "one"), icon(202, "two")],
        ..CustomIcons::default()
    });
    let wanted: Value<Uuid> = uuid(201).into();
    database.group_mut(uuid(2)).unwrap().custom_icon = wanted.clone();
    let entry = database.entry_mut(uuid(10)).unwrap();
    entry.current.custom_icon = wanted.clone();
    let entry = database.entry_mut(uuid(11)).unwrap();
    entry.history.as_mut().unwrap().versions[0].custom_icon = wanted;
    database
}

fn changed_icons(change: impl FnOnce(&mut Database)) -> Database {
    let mut database = with_icons();
    change(&mut database);
    database
}

/// The icons with their images, the time of the last change behind them.
fn icons(database: &Database) -> Vec<(Uuid, String, Option<i64>)> {
    let icons = database.meta.custom_icons.iter().flat_map(|all| &all.icons);
    let icons = icons.map(|icon| {
        let image = icon.data.known().unwrap().expose().to_vec();
        let time = icon.last_modified.get().map(seconds);
        (icon.uuid.unwrap(), String::from_utf8(image).unwrap(), time)
    });
    icons.collect()
}

/// What the entry 10, the group 2 and the earlier version of the entry 11
/// show.
fn references(database: &Database) -> [Option<Uuid>; 3] {
    let earlier = &database.entry(uuid(11)).unwrap().earlier_versions()[0];
    [
        current(database, 10).custom_icon(),
        database.group(uuid(2)).unwrap().custom_icon(),
        earlier.custom_icon(),
    ]
}

fn image(text: &str) -> SecretBytes {
    SecretBytes::from(text.as_bytes().to_vec())
}

#[test]
fn an_icon_that_only_one_side_has_is_taken() {
    let more = changed_icons(|own| {
        let icons = own.meta.custom_icons.as_mut().unwrap();
        icons.icons.push(icon(203, "three"));
    });
    let merged = merged(&with_icons(), &more);
    assert!(merged.database == more);
    assert!(merged.local.others && merged.local.objects.is_empty());
    assert!(merged.remote.is_empty());
    assert_eq!(merged.log, Log::default());
}

#[test]
fn the_newer_image_counts() {
    let replace = |text: &'static str, time| {
        changed_icons(|own| {
            replace_icon_image(own, uuid(201), image(text), at(time)).unwrap();
        })
    };
    let merged = merged(&replace("old", 10), &replace("new", 20));
    let expected = (uuid(201), "new".to_owned(), Some(20));
    assert_eq!(icons(&merged.database)[0], expected);
    assert_eq!(merged.log, Log::default());
}

/// Both images are equally new, or have no time. The same one is taken on
/// every device, and the user is told: the other one is gone.
#[test]
fn two_images_with_the_same_time() {
    for time in [at(10).into(), Value::Absent] {
        let replace = |text: &str| {
            changed_icons(|own| {
                let icon = &mut own.meta.custom_icons.as_mut().unwrap().icons[0];
                icon.data = Arc::new(image(text)).into();
                icon.last_modified = time.clone();
            })
        };
        let (left, right) = (replace("left"), replace("right"));
        let merged = merged(&left, &right);
        let taken = icons(&merged.database)[0].1.clone();
        let discarded = match taken.as_str() {
            "left" => Side::Remote,
            "right" => Side::Local,
            _ => panic!("{taken}"),
        };
        let subject = Subject::Icon(uuid(201));
        assert_eq!(merged.log.conflicts, [Conflict { subject, discarded }]);
        // The other image wins on no side.
        let back = merge(&right, &left).unwrap();
        assert_eq!(icons(&back.database)[0].1, taken);
    }
}

/// The references go with the icon. No entry and no group counts as changed
/// because of that, neither in the log nor by its time.
#[test]
fn a_deleted_icon_takes_its_references_with_it() {
    let deleted = changed_icons(|own| {
        delete_icons(own, &[uuid(201)], None, at(10)).unwrap();
    });
    let merged = merged(&with_icons(), &deleted);
    assert!(merged.database == deleted);
    assert_eq!(merged.log, Log::default());
    assert!(merged.remote.is_empty());
}

/// The device that has deleted the icon has chosen another one in its place.
#[test]
fn a_replaced_icon_is_replaced_everywhere() {
    let replaced = changed_icons(|own| {
        delete_icons(own, &[uuid(201)], Some(uuid(202)), at(10)).unwrap();
    });
    let merged = merged(&with_icons(), &replaced);
    assert_eq!(references(&merged.database), [Some(uuid(202)); 3]);
    assert!(merged.database == replaced);
    assert_eq!(merged.log, Log::default());
}

/// Somebody has given the icon a new image after the other device deleted it.
#[test]
fn an_icon_that_was_changed_after_its_deletion_stays() {
    let deleted = changed_icons(|own| {
        delete_icons(own, &[uuid(201)], None, at(10)).unwrap();
    });
    for (time, is_kept, after) in [(20, true, 20), (10, true, 11), (9, false, 0)] {
        let renewed = changed_icons(|own| {
            replace_icon_image(own, uuid(201), image("new"), at(time)).unwrap();
        });
        let merged = merged(&deleted, &renewed);
        assert_eq!(merged.log, Log::default());
        let found = icons(&merged.database);
        if is_kept {
            let expected = (uuid(201), "new".to_owned(), Some(after));
            assert!(found.contains(&expected), "{time}");
            assert_eq!(records(&merged.database), []);
            assert_eq!(references(&merged.database), [Some(uuid(201)); 3]);
        } else {
            assert_eq!(found.len(), 1);
            assert_eq!(references(&merged.database), [None; 3]);
        }
    }
}

/// Somebody has given the icon to an entry on a device that did not know the
/// deletion yet. An entry that had the icon before does not keep it.
#[test]
fn an_icon_that_was_chosen_after_its_deletion_stays() {
    let deleted = changed_icons(|own| {
        delete_icons(own, &[uuid(201)], None, at(10)).unwrap();
    });
    for (time, is_kept) in [(20, true), (9, false)] {
        let chosen = changed_icons(|own| {
            let mut version = current(own, 12).clone();
            version.custom_icon = uuid(201).into();
            assert_eq!(change_entry(own, uuid(12), version, at(time)), Ok(true));
        });
        let merged = merged(&deleted, &chosen);
        let database = &merged.database;
        let has_icon = icons(database).iter().any(|(icon, ..)| *icon == uuid(201));
        assert_eq!(has_icon, is_kept);
        assert_eq!(records(database).is_empty(), is_kept);
        let expected = is_kept.then_some(uuid(201));
        assert_eq!(current(database, 12).custom_icon(), expected);
        assert_eq!(changed(current(database, 12)), Some(time));
        assert_eq!(references(database), [expected; 3]);
        assert_eq!(merged.log, Log::default());
    }
}

/// An entry got a new password on one device, and its icon was deleted on the
/// other one. Neither of it undoes the other.
#[test]
fn a_change_of_an_entry_whose_icon_was_deleted() {
    let deleted = changed_icons(|own| {
        delete_icons(own, &[uuid(201)], None, at(30)).unwrap();
    });
    let with_password = changed_icons(|own| {
        let mut version = current(own, 10).clone();
        version.set_field("Password", "changed".into(), true);
        assert_eq!(change_entry(own, uuid(10), version, at(20)), Ok(true));
    });
    let merged = merged(&deleted, &with_password);
    let entry = merged.database.entry(uuid(10)).unwrap();
    assert_eq!(entry.current.text("Password"), "changed");
    assert!(entry.versions().all(|own| own.custom_icon().is_none()));
    assert_eq!(entry.earlier_versions().len(), 2);
    assert_eq!(merged.log, Log::default());
}

/// Without an identifier an icon can only be told from others by its content.
#[test]
fn icons_without_an_identifier() {
    let with = |images: &[&str]| {
        changed_icons(|own| {
            let icons = &mut own.meta.custom_icons.as_mut().unwrap().icons;
            icons.clear();
            icons.extend(images.iter().map(|image| CustomIcon {
                uuid: None,
                ..icon(0, image)
            }));
        })
    };
    let merged = merged(&with(&["a", "b", "b"]), &with(&["b", "c"]));
    let icons = &merged.database.meta.custom_icons.as_ref().unwrap().icons;
    let mut images: Vec<_> = icons
        .iter()
        .map(|icon| icon.data.known().unwrap().expose().to_vec())
        .collect();
    images.sort_unstable();
    assert_eq!(images, [b"a", b"b", b"b", b"c"]);
}

/// Versions without a time compete for the places in a history. One side has
/// lost their references to an icon, and they come back with it. Which ones
/// stay must not depend on that, or the next merge would choose others.
#[test]
fn an_icon_does_not_decide_which_versions_stay() {
    for first in (0..100).step_by(10) {
        let before = changed_icons(|own| {
            own.meta.history_max_items = 3.into();
            let entry = own.entry_mut(uuid(11)).unwrap();
            let version = |number: u32| {
                let mut version = EntryVersion::with_uuid(uuid(11));
                version.set_field("Title", format!("Title {number}").into(), false);
                version.custom_icon = uuid(201).into();
                version
            };
            entry.history.as_mut().unwrap().versions = (first..first + 6).map(version).collect();
        });
        let mut deleted = before.clone();
        delete_icons(&mut deleted, &[uuid(201)], None, at(10)).unwrap();
        let mut in_use = before;
        for number in [10, 11] {
            let mut version = current(&in_use, number).clone();
            version.set_field("Title", "Changed later".into(), false);
            change_entry(&mut in_use, uuid(number), version, at(20)).unwrap();
        }
        let merged = merged(&deleted, &in_use).database;
        let versions = merged.entry(uuid(11)).unwrap().earlier_versions();
        let undated = versions.iter().filter(|own| own.times.is_none());
        assert_eq!(undated.count(), 2);
    }
}

/// Two versions differ in nothing but the icon. Only the reference that has to
/// do with the deletion changes, and the other version stays as it is.
#[test]
fn versions_that_differ_only_in_the_icon() {
    let before = changed_icons(|own| {
        let entry = own.entry_mut(uuid(11)).unwrap();
        let version = |icon: Value<Uuid>| {
            let mut version = EntryVersion::with_uuid(uuid(11));
            version.custom_icon = icon;
            version
        };
        let versions = vec![version(uuid(201).into()), version(Value::Absent)];
        entry.history.as_mut().unwrap().versions = versions;
    });
    let mut deleted = before.clone();
    delete_icons(&mut deleted, &[uuid(201)], Some(uuid(202)), at(10)).unwrap();
    // The icon is gone, or the other side has used it once more.
    for (changed, expected) in [(&[11][..], uuid(202)), (&[10, 11], uuid(201))] {
        let mut other = before.clone();
        for number in changed {
            let mut version = current(&other, *number).clone();
            version.set_field("Title", "Changed later".into(), false);
            change_entry(&mut other, uuid(*number), version, at(20)).unwrap();
        }
        let merged = merged(&deleted, &other).database;
        let versions = merged.entry(uuid(11)).unwrap().earlier_versions();
        let undated = versions.iter().filter(|own| own.times.is_none());
        let mut icons: Vec<_> = undated.map(EntryVersion::custom_icon).collect();
        icons.sort_unstable();
        assert_eq!(icons, [None, Some(expected)]);
    }
}
