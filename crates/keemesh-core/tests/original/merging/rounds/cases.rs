//! What happens on the device with this program and on the one with the original.

use keemesh_core::{
    edit::{
        ProtectedFields, change_entry, delete_icons, delete_permanently, move_to,
        note_master_key_change, note_settings_change, rename_icon, set_colour,
        set_entry_templates_group, set_history_limits, set_memory_protection, set_name,
        set_recycle_bin, set_recycle_bin_enabled,
    },
    kdbx::Attachment,
    model::{AttachedFile, CustomDataItem, Database, Unknown, Uuid, Value},
    secret::SecretBytes,
};

use super::super::cases::{set_group_name, set_title};
use crate::{
    doc,
    example::{at, current, uuid},
};

/// What happens on the two devices.
pub(super) struct Case {
    pub(super) name: &'static str,
    /// Changes the database of the device with this program and that of the
    /// device with the original. The flag exchanges what they do.
    pub(super) change: fn(&mut Database, &mut Database, bool),
}

/// Two different values, exchanged or not.
fn values<T>(first: T, second: T, is_exchanged: bool) -> [T; 2] {
    if is_exchanged {
        [second, first]
    } else {
        [first, second]
    }
}

/// The two devices, exchanged or not.
fn devices<'d>(
    here: &'d mut Database,
    there: &'d mut Database,
    is_exchanged: bool,
) -> [&'d mut Database; 2] {
    values(here, there, is_exchanged)
}

pub(super) fn set_item(database: &mut Database, value: &str, time: Option<i64>, settings: i64) {
    let data = database.meta.custom_data.get_or_insert_default();
    data.items = vec![CustomDataItem {
        key: Some("plugin".into()),
        value: Some(value.into()),
        last_modified: time.map_or(Value::Absent, |time| at(time).into()),
        ..CustomDataItem::default()
    }];
    note_settings_change(database, at(settings));
}

pub(super) fn icons(database: &Database) -> Vec<Uuid> {
    let icons = database.meta.custom_icons.iter().flat_map(|all| &all.icons);
    icons.filter_map(|icon| icon.uuid).collect()
}

fn protect_user_names(database: &mut Database, now: i64) {
    let mut fields = ProtectedFields::of(&database.meta);
    fields.user_name = true;
    set_memory_protection(database, fields, at(now));
}

fn move_object(database: &mut Database, object: u8, group: u8, now: i64) {
    move_to(database, uuid(object), uuid(group), None, at(now)).unwrap();
}

fn delete(database: &mut Database, object: u8, now: i64) {
    delete_permanently(database, uuid(object), at(now)).unwrap();
}

/// Elements of a later version of the format, which the original drops.
fn unknown() -> Unknown {
    let (database, _) = doc::read(&doc::with_meta("<New>1</New>")).unwrap();
    database.meta.unknown
}

/// What a file of KDBX 4.0 cannot hold.
fn add_newer_parts(database: &mut Database) {
    let icon = icons(database)[1];
    rename_icon(database, icon, "New", at(50)).unwrap();
    database.group_mut(uuid(2)).unwrap().tags = Some("one;two".into());
    let entry = database.entry_mut(uuid(10)).unwrap();
    entry.current.quality_check = false.into();
    entry.history.as_mut().unwrap().versions[0].quality_check = false.into();
    move_object(database, 11, 5, 50);
    move_object(database, 3, 5, 50);
    set_item(database, "one", Some(50), 50);
}

pub(super) const CASES: &[Case] = &[
    Case {
        name: "a setting in the same second",
        change: |here, there, is_exchanged| {
            let names = values("One", "Other", is_exchanged);
            set_name(here, names[0], at(50)).unwrap();
            set_name(there, names[1], at(50)).unwrap();
        },
    },
    Case {
        name: "custom data in the same second",
        change: |here, there, is_exchanged| {
            let values = values("one", "other", is_exchanged);
            set_item(here, values[0], Some(50), 50);
            set_item(there, values[1], Some(50), 50);
        },
    },
    Case {
        name: "custom data without a time, the settings from the same second",
        change: |here, there, is_exchanged| {
            let values = values("one", "other", is_exchanged);
            set_item(here, values[0], None, 50);
            set_item(there, values[1], None, 50);
        },
    },
    Case {
        name: "custom data without a time, the settings of the original are newer",
        change: |here, there, is_exchanged| {
            let values = values("one", "other", is_exchanged);
            set_item(here, values[0], None, 50);
            set_item(there, values[1], None, 60);
        },
    },
    Case {
        name: "custom data without a time, the settings of the original are older",
        change: |here, there, is_exchanged| {
            let values = values("one", "other", is_exchanged);
            set_item(here, values[0], None, 60);
            set_item(there, values[1], None, 50);
        },
    },
    Case {
        name: "an entry is moved in the same second",
        change: |here, there, is_exchanged| {
            let groups = values(4, 5, is_exchanged);
            move_object(here, 10, groups[0], 50);
            move_object(there, 10, groups[1], 50);
        },
    },
    Case {
        name: "a group is moved in the same second",
        change: |here, there, is_exchanged| {
            let groups = values(4, 5, is_exchanged);
            move_object(here, 3, groups[0], 50);
            move_object(there, 3, groups[1], 50);
        },
    },
    Case {
        name: "groups are moved into each other, that of the original first",
        change: |here, there, is_exchanged| {
            let [one, other] = values(2, 4, is_exchanged);
            move_object(here, one, other, 60);
            move_object(there, other, one, 50);
        },
    },
    Case {
        name: "groups are moved into each other, that of the original last",
        change: |here, there, is_exchanged| {
            let [one, other] = values(2, 4, is_exchanged);
            move_object(here, one, other, 50);
            move_object(there, other, one, 60);
        },
    },
    Case {
        name: "groups are moved into each other in the same second",
        change: |here, there, is_exchanged| {
            let [one, other] = values(2, 4, is_exchanged);
            move_object(here, one, other, 50);
            move_object(there, other, one, 50);
        },
    },
    Case {
        name: "an icon is renamed in the same second",
        change: |here, there, is_exchanged| {
            let names = values("One", "Other", is_exchanged);
            let icon = icons(here)[1];
            rename_icon(here, icon, names[0], at(50)).unwrap();
            rename_icon(there, icon, names[1], at(50)).unwrap();
        },
    },
    Case {
        name: "an entry is changed in the same second",
        change: |here, there, is_exchanged| {
            let titles = values("One", "Other", is_exchanged);
            set_title(here, 10, titles[0], 50);
            set_title(there, 10, titles[1], 50);
        },
    },
    Case {
        name: "an entry is changed in the same second and later once more",
        change: |here, there, is_exchanged| {
            let titles = values("One", "Other", is_exchanged);
            set_title(here, 10, titles[0], 50);
            set_title(there, 10, titles[1], 50);
            set_title(here, 10, "Later here", 60);
            set_title(there, 10, "Later there", 70);
        },
    },
    Case {
        name: "a group is changed in the same second",
        change: |here, there, is_exchanged| {
            let names = values("One", "Other", is_exchanged);
            set_group_name(here, 2, names[0], 50);
            set_group_name(there, 2, names[1], 50);
        },
    },
    Case {
        name: "an icon is replaced by another one",
        change: |here, there, is_exchanged| {
            let [own, _] = devices(here, there, is_exchanged);
            let icons = icons(own);
            delete_icons(own, &[icons[0]], Some(icons[1]), at(50)).unwrap();
        },
    },
    Case {
        name: "an icon is deleted",
        change: |here, there, is_exchanged| {
            let [own, _] = devices(here, there, is_exchanged);
            let icon = icons(own)[0];
            delete_icons(own, &[icon], None, at(50)).unwrap();
        },
    },
    Case {
        name: "an icon is deleted, and an entry with it is changed after that",
        change: |here, there, is_exchanged| {
            let [own, other] = devices(here, there, is_exchanged);
            let icon = icons(own)[0];
            delete_icons(own, &[icon], None, at(50)).unwrap();
            set_title(other, 11, "After", 60);
        },
    },
    Case {
        name: "the protection of a field",
        change: |here, there, is_exchanged| {
            let [own, _] = devices(here, there, is_exchanged);
            protect_user_names(own, 50);
        },
    },
    Case {
        name: "the protection of a field and another setting in the same second",
        change: |here, there, is_exchanged| {
            let [own, other] = devices(here, there, is_exchanged);
            protect_user_names(own, 50);
            other.meta.maintenance_history_days = 7.into();
            note_settings_change(other, at(50));
        },
    },
    Case {
        name: "the limit of the history on one device",
        change: |here, there, is_exchanged| {
            let [own, _] = devices(here, there, is_exchanged);
            set_history_limits(own, Some(3), None, at(50));
        },
    },
    Case {
        name: "the limit of the history on both devices",
        change: |here, there, is_exchanged| {
            let limits = values(3, 7, is_exchanged);
            set_history_limits(here, Some(limits[0]), None, at(50));
            set_history_limits(there, Some(limits[1]), None, at(40));
        },
    },
    Case {
        name: "the recycle bin of one device is gone on the other one",
        change: |here, there, is_exchanged| {
            let [own, other] = devices(here, there, is_exchanged);
            set_recycle_bin(own, Some(uuid(5)), at(50)).unwrap();
            delete(other, 5, 60);
        },
    },
    Case {
        name: "the recycle bins of both devices are gone on the other one",
        change: |here, there, is_exchanged| {
            let [own, other] = devices(here, there, is_exchanged);
            set_recycle_bin(own, Some(uuid(5)), at(50)).unwrap();
            delete(other, 5, 60);
            delete(own, 4, 60);
        },
    },
    Case {
        name: "an entry is moved after its deletion",
        change: |here, there, is_exchanged| {
            let [own, other] = devices(here, there, is_exchanged);
            delete(own, 10, 50);
            move_object(other, 10, 5, 60);
        },
    },
    Case {
        name: "an entry is changed after its deletion",
        change: |here, there, is_exchanged| {
            let [own, other] = devices(here, there, is_exchanged);
            delete(own, 10, 50);
            set_title(other, 10, "After", 60);
        },
    },
    Case {
        name: "a group is changed after its deletion",
        change: |here, there, is_exchanged| {
            let [own, other] = devices(here, there, is_exchanged);
            delete(own, 2, 50);
            set_group_name(other, 2, "After", 60);
        },
    },
    Case {
        name: "an entry comes into a group after the deletion of the group",
        change: |here, there, is_exchanged| {
            let [own, other] = devices(here, there, is_exchanged);
            delete(own, 2, 50);
            move_object(other, 10, 2, 60);
        },
    },
    Case {
        name: "a clock is behind",
        change: |here, there, is_exchanged| {
            let [own, other] = devices(here, there, is_exchanged);
            set_title(own, 10, "New", 50);
            *other.entry_mut(uuid(10)).unwrap() = own.entry(uuid(10)).unwrap().clone();
            let entry = other.entry_mut(uuid(10)).unwrap();
            let newest = entry.current.clone();
            entry.history.as_mut().unwrap().versions.push(newest);
            entry.current.set_field("Title", "Behind".into(), false);
            entry.current.times.as_mut().unwrap().last_modified = at(20).into();
        },
    },
    Case {
        name: "something that the original does not know",
        change: |here, _, is_exchanged| {
            here.unknown = unknown();
            if is_exchanged {
                here.meta.unknown = unknown();
                here.root.unknown = unknown();
            }
        },
    },
    Case {
        name: "elements that the original does not know in objects",
        change: |here, there, is_exchanged| {
            let [own, _] = devices(here, there, is_exchanged);
            own.group_mut(uuid(2)).unwrap().unknown = unknown();
            let entry = own.entry_mut(uuid(10)).unwrap();
            entry.current.unknown = unknown();
            entry.history.as_mut().unwrap().versions[0].unknown = unknown();
        },
    },
    Case {
        name: "parts that only KDBX 4.1 has",
        change: |here, there, is_exchanged| {
            let [own, _] = devices(here, there, is_exchanged);
            add_newer_parts(own);
        },
    },
    Case {
        name: "the master key is changed",
        change: |here, there, is_exchanged| {
            let [own, _] = devices(here, there, is_exchanged);
            note_master_key_change(own, at(50));
        },
    },
    Case {
        name: "a large attachment and the usual limits",
        change: |here, there, is_exchanged| {
            for database in [&mut *here, &mut *there] {
                let size = 6 * 1024 * 1024;
                set_history_limits(database, Some(10), Some(size), at(2));
            }
            let [own, _] = devices(here, there, is_exchanged);
            let mut version = current(own, 10).clone();
            let content = vec![7; 7 * 1024 * 1024];
            version.attachments = vec![AttachedFile {
                name: "large".into(),
                content: Attachment::new(SecretBytes::from(content), false),
                unknown: Unknown::default(),
            }];
            change_entry(own, uuid(10), version, at(50)).unwrap();
            set_title(own, 10, "Later", 60);
        },
    },
    Case {
        name: "an icon is replaced on one device and deleted on the other one",
        change: |here, there, is_exchanged| {
            let [own, other] = devices(here, there, is_exchanged);
            let icons = icons(own);
            delete_icons(own, &[icons[0]], Some(icons[1]), at(50)).unwrap();
            delete_icons(other, &[icons[0]], None, at(51)).unwrap();
        },
    },
    Case {
        name: "an icon without a time has two names",
        change: |here, there, is_exchanged| {
            let names = values("One", "Other", is_exchanged);
            for (own, name) in [here, there].into_iter().zip(names) {
                let icon = &mut own.meta.custom_icons.as_mut().unwrap().icons[1];
                icon.name = Some(name.into());
                icon.last_modified = Value::Absent;
            }
        },
    },
    Case {
        name: "general settings that the original keeps",
        change: |here, there, is_exchanged| {
            let [own, _] = devices(here, there, is_exchanged);
            own.meta.master_key_change_recommended = 30.into();
            own.meta.master_key_change_forced = 60.into();
            own.meta.master_key_change_forced_once = true.into();
            note_settings_change(own, at(50));
        },
    },
    Case {
        name: "a colour in the same second",
        change: |here, there, is_exchanged| {
            let colours = values([1, 2, 3], [4, 5, 6], is_exchanged);
            set_colour(here, Some(colours[0]), at(50));
            set_colour(there, Some(colours[1]), at(50));
        },
    },
    Case {
        name: "the recycle bin is switched off",
        change: |here, there, is_exchanged| {
            let [own, _] = devices(here, there, is_exchanged);
            set_recycle_bin_enabled(own, false, at(50));
        },
    },
    Case {
        name: "the group for templates of one device is gone on the other one",
        change: |here, there, is_exchanged| {
            for own in [&mut *here, &mut *there] {
                set_entry_templates_group(own, Some(uuid(4)), at(2)).unwrap();
            }
            let [own, other] = devices(here, there, is_exchanged);
            set_entry_templates_group(own, Some(uuid(5)), at(50)).unwrap();
            delete(other, 5, 60);
        },
    },
    Case {
        name: "custom data with a time on one device only",
        change: |here, there, is_exchanged| {
            let [own, other] = devices(here, there, is_exchanged);
            set_item(own, "one", Some(50), 50);
            set_item(other, "other", None, 50);
        },
    },
    Case {
        name: "many changes beyond the limit",
        change: |here, there, is_exchanged| {
            for own in [&mut *here, &mut *there] {
                set_history_limits(own, Some(2), None, at(2));
            }
            let [own, other] = devices(here, there, is_exchanged);
            set_title(own, 10, "One", 50);
            for number in 0..4 {
                set_title(other, 10, &format!("Other {number}"), 60 + number);
            }
        },
    },
    Case {
        name: "a clock that ran ahead and a full history",
        change: |here, there, is_exchanged| {
            for own in [&mut *here, &mut *there] {
                set_history_limits(own, Some(3), None, at(2));
                set_title(own, 10, "Ahead", 90_000);
            }
            let [own, other] = devices(here, there, is_exchanged);
            set_title(own, 10, "One 1", 50);
            set_title(own, 10, "One 2", 60);
            set_title(other, 10, "Other", 70);
        },
    },
    Case {
        name: "an entry without a history",
        change: |here, there, is_exchanged| {
            for own in [&mut *here, &mut *there] {
                own.entry_mut(uuid(10)).unwrap().history = None;
            }
            let [own, _] = devices(here, there, is_exchanged);
            set_title(own, 10, "One", 50);
        },
    },
    Case {
        name: "the same content is saved again",
        change: |here, there, is_exchanged| {
            let [own, other] = devices(here, there, is_exchanged);
            set_title(own, 10, "One", 50);
            let entry = other.entry_mut(uuid(10)).unwrap();
            let old = entry.current.clone();
            entry.current.times.as_mut().unwrap().last_modified = at(60).into();
            entry.history.as_mut().unwrap().versions.push(old);
        },
    },
    Case {
        name: "a field is not protected any more",
        change: |here, there, is_exchanged| {
            let [own, other] = devices(here, there, is_exchanged);
            let entry = &mut own.entry_mut(uuid(10)).unwrap().current;
            entry
                .fields
                .iter_mut()
                .for_each(|field| field.protected = false);
            set_title(other, 10, "Other", 50);
        },
    },
    Case {
        name: "an entry is used",
        change: |here, there, is_exchanged| {
            let [own, _] = devices(here, there, is_exchanged);
            let entry = &mut own.entry_mut(uuid(10)).unwrap().current;
            let times = entry.times.as_mut().unwrap();
            times.usage_count = 9.into();
            times.last_accessed = at(50).into();
        },
    },
    Case {
        name: "an entry is deleted on both devices",
        change: |here, there, is_exchanged| {
            let [own, other] = devices(here, there, is_exchanged);
            delete(own, 10, 50);
            delete(other, 10, 60);
        },
    },
    Case {
        name: "a group is moved after its deletion",
        change: |here, there, is_exchanged| {
            let [own, other] = devices(here, there, is_exchanged);
            delete(own, 2, 50);
            move_object(other, 2, 4, 60);
        },
    },
];
