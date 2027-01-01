//! A family with four devices, and everything that happens there (SYNC-23):
//! wrong clocks, other programs, extensions that write into the settings, old
//! copies that somebody puts back, and files with repeated identifiers.

use std::collections::BTreeMap;

use keemesh_core::{
    merge::repair,
    model::{CustomDataItem, Database, Entry, Unknown, Uuid, Value},
};

use crate::{
    checks::assert_same,
    doc,
    example::at,
    lacking::filled,
    maker::Maker,
    properties::{Seed, change, come_to_rest, normal, save_elsewhere, seeds, sync},
};

const DEVICES: usize = 4;
/// By how many seconds the clocks are wrong.
const CLOCKS: [i64; DEVICES] = [0, 150, -200, 3000];

/// An extension writes an item into the settings. Some of them set the time of
/// the item, others do not.
fn write_item(maker: &mut Maker, database: &mut Database, now: i64) {
    let name = format!("extension {}", maker.below(3));
    let has_time = maker.once_in(2);
    let item = CustomDataItem {
        key: Some(name.into()),
        value: Some(maker.text().into()),
        last_modified: if has_time {
            at(now).into()
        } else {
            Value::Absent
        },
        ..CustomDataItem::default()
    };
    let meta = &mut database.meta;
    let items = &mut meta.custom_data.get_or_insert_default().items;
    items.retain(|own| own.key != item.key);
    items.push(item);
    meta.settings_changed = at(now).into();
}

/// Elements of a later version of the format.
fn unknown(maker: &mut Maker) -> Unknown {
    let content = format!("<New>{}</New><New a=\"1\"/>", maker.below(3));
    let (database, _) = doc::read(&doc::with_meta(&content)).unwrap();
    database.meta.unknown
}

/// Another program knows more than this one.
fn write_unknown(maker: &mut Maker, database: &mut Database) {
    let content = unknown(maker);
    match maker.below(4) {
        0 => database.meta.unknown = content,
        1 => database.root.unknown = content,
        2 => database.root_unknown = content,
        _ => database.unknown = content,
    }
}

/// Another program copies an entry together with its identifier.
fn repeat_an_entry(maker: &mut Maker, database: &mut Database) -> bool {
    let entries: Vec<Entry> = database.entries().cloned().collect();
    let groups: Vec<Uuid> = database.groups().map(|group| group.uuid).collect();
    if entries.is_empty() {
        return false;
    }
    let mut copy = maker.one_of(&entries);
    let title = maker.text();
    copy.current.set_field("Title", title.into(), false);
    let group = maker.one_of(&groups);
    database.group_mut(group).unwrap().entries.push(copy);
    true
}

#[test]
fn four_devices_with_everything_that_happens() {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let seeds = seeds(300);
    for seed in seeds.clone() {
        let _named = Seed(seed);
        let mut maker = Maker::new(seed, seed % 2 == 1);
        let mut target = maker.database(0);
        let mut devices = [(); DEVICES].map(|()| target.clone());
        let mut copies = vec![target.clone()];
        for round in 0..20 {
            let number = maker.below(DEVICES);
            let now = CLOCKS[number] + round * 40;
            let device = &mut devices[number];
            let what = match maker.below(16) {
                0 => {
                    *device = maker.one_of(&copies);
                    "an old copy on a device"
                }
                1 => {
                    target = maker.one_of(&copies);
                    "an old copy on the target"
                }
                2 => {
                    copies.push(device.clone());
                    "copies"
                }
                3 | 4 => {
                    write_item(&mut maker, device, now);
                    "items of extensions"
                }
                5 => {
                    write_unknown(&mut maker, device);
                    "unknown elements"
                }
                6 => {
                    save_elsewhere(&mut maker, device);
                    "saved by another program"
                }
                7 => {
                    let is_repeated = repeat_an_entry(&mut maker, device);
                    assert_eq!(repair(device).unwrap().len(), usize::from(is_repeated));
                    "repeated identifiers"
                }
                _ => {
                    let count = maker.below(6);
                    change(&mut maker, device, count, now);
                    "changes"
                }
            };
            *counts.entry(what).or_default() += 1;
            if maker.once_in(2) {
                sync(&mut devices[number], &mut target);
            }
        }
        let rounds = come_to_rest(&mut devices, &mut target, 5);
        *counts.entry("more than one round").or_default() += usize::from(rounds > 1);
        for (number, device) in devices.iter().enumerate() {
            let target = filled(&target, device);
            let what = format!("device {number}");
            assert_same(&normal(device), &normal(&target), &what);
        }
    }
    println!("{counts:#?}");
}
