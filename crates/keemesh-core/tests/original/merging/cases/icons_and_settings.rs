//! The same for icons, settings and custom data.

use keemesh_core::{
    edit::{
        add_icon, change_entry, delete_icons, delete_permanently, note_settings_change,
        rename_icon, set_history_limits, set_name, set_recycle_bin,
    },
    model::{CustomDataItem, Database, Uuid, Value},
    secret::SecretBytes,
};

use super::{Devices, both_ways, is_there, ours, seconds, set_title, title};
use crate::{
    example::{at, current, database, uuid},
    tool::Original,
};

/// An image is not looked at, so any bytes will do.
fn add_example_icon(database: &mut Database, number: u8) -> Uuid {
    let image = SecretBytes::from(vec![number; 8]);
    add_icon(database, image, &format!("Icon {number}"), at(-500)).unwrap()
}

fn set_icon(database: &mut Database, entry: u8, icon: Uuid, now: i64) {
    let mut version = current(database, entry).clone();
    version.custom_icon = icon.into();
    assert!(change_entry(database, uuid(entry), version, at(now)).unwrap());
}

fn icons(database: &Database) -> Vec<(Uuid, i64)> {
    let icons = database.meta.custom_icons.iter().flat_map(|all| &all.icons);
    let mut icons: Vec<_> = icons
        .map(|icon| (icon.uuid.unwrap(), seconds(&icon.last_modified)))
        .collect();
    icons.sort();
    icons
}

fn sorted<const N: usize>(mut icons: [(Uuid, i64); N]) -> [(Uuid, i64); N] {
    icons.sort();
    icons
}

fn icon_name(database: &Database, icon: Uuid) -> Option<&str> {
    let mut icons = database.meta.custom_icons.iter().flat_map(|all| &all.icons);
    let icon = icons.find(|own| own.uuid == Some(icon))?;
    icon.name.as_ref().map(|name| name.expose())
}

#[test]
fn custom_icons() {
    let Some(original) = Original::find() else {
        return;
    };
    let mut old = database();
    let [unused, changed, same_second, used] =
        [1, 2, 3, 4].map(|number| add_example_icon(&mut old, number));
    set_icon(&mut old, 10, used, -400);
    let mut devices = Devices::new(old);
    let Devices { one, other } = &mut devices;
    let new = add_example_icon(other, 5);
    rename_icon(one, changed, "One", at(10)).unwrap();
    rename_icon(other, changed, "Other", at(20)).unwrap();
    delete_icons(one, &[unused, used], None, at(30)).unwrap();
    delete_icons(one, &[same_second], None, at(35)).unwrap();
    rename_icon(other, same_second, "Same second", at(35)).unwrap();
    // The entry is changed after the icon was deleted, and still has it.
    set_title(other, 10, "After", 40);

    let found = both_ways(&original, one, other);
    let own = ours(one, other);
    for found in &found {
        assert_eq!(icons(found), sorted([(changed, 20), (new, -500)]));
        assert_eq!(icon_name(found, changed), Some("Other"));
        assert_eq!(title(current(found, 10)), "After");
        // No reference is left without an icon.
        assert_eq!(current(found, 10).custom_icon(), None);
    }
    // This program keeps what is used or may be newer.
    let expected = [(changed, 20), (new, -500), (same_second, 36), (used, 31)];
    assert_eq!(icons(&own), sorted(expected));
    assert_eq!(current(&own, 10).custom_icon(), Some(used));

    // The device that has deleted them opens the result with the original, or
    // gets it from there: the icons stay, and the records are gone.
    for found in both_ways(&original, one, &own) {
        assert_eq!(icons(&found), sorted(expected));
        assert_eq!(current(&found, 10).custom_icon(), Some(used));
        let records = found.deleted_objects.iter().flat_map(|all| &all.objects);
        assert_eq!(
            records.map(|record| record.uuid).collect::<Vec<_>>(),
            [unused]
        );
    }
}

fn data(database: &Database) -> Vec<(String, String)> {
    let items = database
        .meta
        .custom_data
        .iter()
        .flat_map(|data| &data.items);
    let mut items: Vec<_> = items
        .map(|item| {
            let [key, value] = [&item.key, &item.value];
            let text = |text: &Option<keemesh_core::secret::SharedText>| {
                text.as_ref().unwrap().expose().to_owned()
            };
            (text(key), text(value))
        })
        .collect();
    items.sort();
    items
}

fn set_item(database: &mut Database, key: &str, value: &str, time: Option<i64>) {
    let data = database.meta.custom_data.get_or_insert_default();
    data.items.push(CustomDataItem {
        key: Some(key.into()),
        value: Some(value.into()),
        last_modified: time.map_or(Value::Absent, |time| at(time).into()),
        ..CustomDataItem::default()
    });
}

#[test]
fn settings() {
    let Some(original) = Original::find() else {
        return;
    };
    let mut old = database();
    for (key, time) in [("a", Some(1)), ("b", None), ("c", None)] {
        set_item(&mut old, key, "old", time);
    }
    let mut devices = Devices::new(old);
    let Devices { one, other } = &mut devices;
    let known = |device: &mut Database, index: usize, value: &str, time: Option<i64>| {
        let item = &mut device.meta.custom_data.as_mut().unwrap().items[index];
        item.value = Some(value.into());
        item.last_modified = time.map_or(Value::Absent, |time| at(time).into());
    };
    known(one, 0, "one", Some(20));
    known(other, 0, "other", Some(10));
    known(other, 1, "other", Some(10));
    set_item(one, "only one", "one", None);
    set_item(other, "only other", "other", Some(10));
    note_settings_change(other, at(10));
    set_name(one, "One", at(10)).unwrap();
    set_name(other, "Other", at(20)).unwrap();
    // The group that is the recycle bin of one device is gone on the other one.
    set_recycle_bin(one, Some(uuid(5)), at(20)).unwrap();
    set_recycle_bin(other, Some(uuid(4)), at(10)).unwrap();
    delete_permanently(other, uuid(5), at(30)).unwrap();
    // The settings of the first device are the newer ones. Only it has limits.
    set_history_limits(one, Some(3), None, at(50));

    let expected = |c: &str| {
        let all = [
            ("a", "one"),
            ("b", "other"),
            ("c", c),
            ("only one", "one"),
            ("only other", "other"),
        ];
        all.map(|(key, value)| (key.to_owned(), value.to_owned()))
    };
    let found = both_ways(&original, one, other);
    for found in found.iter().chain([&ours(one, other)]) {
        assert_eq!(data(found), expected("old"));
        assert_eq!(found.meta.name.as_ref().unwrap().expose(), "Other");
        assert!(!is_there(found, 5));
    }
    for found in &found {
        assert_eq!(found.meta.recycle_bin(), Some(uuid(4)));
    }
    // The original does not merge the limits. In this program a newer smaller one
    // counts only on the device where it was chosen (KDBX-11).
    assert_eq!(found[0].meta.history_max_items(), Some(3));
    assert_eq!(found[1].meta.history_max_items(), None);
    assert_eq!(ours(one, other).meta.history_max_items(), Some(3));
    assert_eq!(ours(other, one).meta.history_max_items(), None);
}
