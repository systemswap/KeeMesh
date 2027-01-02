//! Two versions of a database that two devices have made of the same old one.
//!
//! The original needs a second or two for every call. So several pairs go into
//! one file: the tree of each one is a branch of a common tree. What the two
//! programs do with a branch does not depend on the others. Of the settings
//! only the custom data comes from all pairs, the rest from the first one.

use std::collections::HashSet;

use keemesh_core::{
    edit::{GroupProperties, change_group, move_to, rename_icon, set_name},
    model::{CustomDataItem, Database, Entry, Group, Meta, Time, Times, Uuid, Value},
};

use super::opened::drop_newer_parts;
use crate::{doc, example::at, maker::Maker, random::without_limits};

/// How many changes each device makes.
const STEPS: usize = 14;
/// How many seconds they take. There are not many, so that both devices often
/// change something in the same second.
const SECONDS: usize = 20;

/// The two versions.
pub(super) struct Pair {
    pub(super) seed: u64,
    pub(super) one: Database,
    pub(super) other: Database,
}

impl Pair {
    pub(super) fn new(seed: u64) -> Self {
        let mut maker = Maker::new(seed, false);
        let [mut one, mut other] = versions(&mut maker);
        let now = at(SECONDS.try_into().unwrap());
        change_the_same(&mut maker, [&mut one, &mut other], now);
        Self { seed, one, other }
    }
}

/// What several devices have made of the same old database. Nothing in it is
/// unknown to the original: it drops that when it opens a file, and other tests
/// show it.
pub(super) fn versions<const DEVICES: usize>(maker: &mut Maker) -> [Database; DEVICES] {
    let mut old = maker.database(0);
    set_missing_times(&mut old);
    [(); DEVICES].map(|()| {
        let mut own = old.clone();
        let mut known = named(&own);
        for _ in 0..STEPS {
            let now = at(maker.below(SECONDS).try_into().unwrap());
            if maker.once_in(8) {
                change_data(maker, &mut own.meta, now);
            } else {
                // Steps that are not possible change nothing.
                let _ = maker.step(&mut own, now);
                name_new_ones(maker, &mut own, &mut known);
            }
        }
        own
    })
}

/// Both devices change the same thing in the same second. That is rare if each
/// one does something at random.
fn change_the_same(maker: &mut Maker, devices: [&mut Database; 2], now: Time) {
    let what = maker.below(5);
    let all: Vec<Uuid> = devices[0].groups().map(|group| group.uuid).collect();
    let group = maker.one_of(&all);
    let icons = devices[0].meta.custom_icons.iter();
    let icons: Vec<Uuid> = icons
        .flat_map(|all| &all.icons)
        .filter_map(|icon| icon.uuid)
        .collect();
    for own in devices {
        let text = maker.text();
        // The other device may not have it any more.
        let _ = match what {
            0 => set_name(own, &text, now),
            1 => match own.group(group).map(GroupProperties::of) {
                Some(Ok(mut properties)) => {
                    properties.name = text.as_str().into();
                    change_group(own, group, &properties, now)
                }
                _ => Ok(false),
            },
            2 => move_to(own, group, maker.one_of(&all), None, now),
            3 if !icons.is_empty() => rename_icon(own, icons[0], &text, now),
            _ => {
                let item = data_item("shared", &text, now.into());
                set_data(&mut own.meta, item, now);
                Ok(true)
            }
        };
    }
}

/// The identifiers of the groups and icons. Those of new ones are really
/// random.
fn named(database: &Database) -> HashSet<Uuid> {
    let icons = database.meta.custom_icons.iter().flat_map(|all| &all.icons);
    let icons = icons.map(|icon| icon.uuid.unwrap());
    database
        .groups()
        .map(|group| group.uuid)
        .chain(icons)
        .collect()
}

/// Gives a new group or icon another identifier, which makes the pair the same
/// in every run.
fn name_new_ones(maker: &mut Maker, database: &mut Database, known: &mut HashSet<Uuid>) {
    let new: Vec<Uuid> = named(database).difference(known).copied().collect();
    for new in new {
        let name = maker.uuid();
        known.insert(name);
        if let Some(group) = database.group_mut(new) {
            group.uuid = name;
        }
        let meta = &mut database.meta;
        if meta.recycle_bin.get() == Some(new) {
            meta.recycle_bin = name.into();
        }
        for icon in meta.custom_icons.iter_mut().flat_map(|all| &mut all.icons) {
            if icon.uuid == Some(new) {
                icon.uuid = Some(name);
            }
        }
    }
}

/// The original takes the time at which it opens the file for one that is
/// missing. Nobody could say what comes out of a merge then. All times that are
/// set here are different.
fn set_missing_times(database: &mut Database) {
    let mut seconds = -20_000;
    let mut set = |time: &mut Value<Time>| {
        if time.get().is_none() {
            seconds += 1;
            *time = at(seconds).into();
        }
    };
    let mut set_all = |times: &mut Option<Times>| {
        let times = times.get_or_insert_default();
        set(&mut times.created);
        set(&mut times.last_modified);
        set(&mut times.last_accessed);
        set(&mut times.location_changed);
    };
    let mut open = vec![&mut database.root];
    while let Some(group) = open.pop() {
        set_all(&mut group.times);
        for entry in &mut group.entries {
            for version in entry.history.iter_mut().flat_map(|own| &mut own.versions) {
                set_all(&mut version.times);
            }
            set_all(&mut entry.current.times);
        }
        open.extend(&mut group.groups);
    }
    let meta = &mut database.meta;
    set(&mut meta.settings_changed);
    set(&mut meta.name_changed);
    set(&mut meta.description_changed);
    set(&mut meta.default_user_name_changed);
    set(&mut meta.recycle_bin_changed);
    set(&mut meta.entry_templates_group_changed);
    set(&mut meta.master_key_changed);
}

fn data_item(key: &str, value: &str, last_modified: Value<Time>) -> CustomDataItem {
    CustomDataItem {
        key: Some(key.into()),
        value: Some(value.into()),
        last_modified,
        ..CustomDataItem::default()
    }
}

/// What an extension of a program does: it writes an item into the settings.
fn set_data(meta: &mut Meta, item: CustomDataItem, now: Time) {
    let data = meta.custom_data.get_or_insert_default();
    data.items.retain(|own| own.key != item.key);
    data.items.push(item);
    meta.settings_changed = now.max(meta.settings_changed.get().unwrap()).into();
}

/// Some extensions write the time of the change into their item, others do not.
fn change_data(maker: &mut Maker, meta: &mut Meta, now: Time) {
    let key = format!("plugin {}", maker.below(5));
    let time = if maker.once_in(2) {
        now.into()
    } else {
        Value::Absent
    };
    set_data(meta, data_item(&key, &maker.text(), time), now);
}

/// One version of each pair, as branches of one tree.
fn together(versions: impl Iterator<Item = Database>) -> Database {
    let mut root = Group::with_uuid(Uuid::from_bytes([7; 16]));
    root.name = Some("Pairs".into());
    let mut all = Database::new(root);
    for version in versions {
        let number = all.root.groups.len();
        if number == 0 {
            all.meta = version.meta;
        } else {
            let icons = version.meta.custom_icons.into_iter();
            let own = all.meta.custom_icons.get_or_insert_default();
            own.icons.extend(icons.flat_map(|icons| icons.icons));
            let items = version.meta.custom_data.into_iter();
            let items = items.flat_map(|data| data.items).map(|mut item| {
                let key = item.key.as_ref().map_or("", |key| key.expose());
                item.key = Some(format!("{key} of {number}").into());
                item
            });
            let own = all.meta.custom_data.get_or_insert_default();
            own.items.extend(items);
        }
        all.root.groups.push(version.root);
        if let Some(deleted) = version.deleted_objects {
            let all = all.deleted_objects.get_or_insert_default();
            all.objects.extend(deleted.objects);
        }
    }
    set_missing_times(&mut all);
    without_limits(all)
}

pub(super) fn bundle(pairs: &[Pair]) -> (Database, Database) {
    let pairs = pairs.iter();
    (
        together(pairs.clone().map(|pair| pair.one.clone())),
        together(pairs.map(|pair| pair.other.clone())),
    )
}

/// Limits for the histories, content that some programs do not know, and what an
/// older program leaves of a file.
pub(super) fn add_other_parts(maker: &mut Maker, database: &mut Database) {
    let number = |maker: &mut Maker, below: usize| i32::try_from(maker.below(below)).unwrap();
    let meta = &mut database.meta;
    if maker.once_in(2) {
        meta.history_max_items = number(maker, 5).into();
    }
    if maker.once_in(3) {
        meta.history_max_size = i64::from(200 * number(maker, 12)).into();
    }
    if maker.once_in(4) {
        drop_newer_parts(database);
    }
    for _ in 0..maker.below(4) {
        add_unknown(maker, database);
    }
}

/// Elements of a later version of the format somewhere in the database.
fn add_unknown(maker: &mut Maker, database: &mut Database) {
    let content = format!("<New>{}</New>", maker.below(2));
    let (from, _) = doc::read(&doc::with_meta(&content)).unwrap();
    let content = from.meta.unknown;
    let entries: Vec<Uuid> = database.entries().map(Entry::uuid).collect();
    let groups: Vec<Uuid> = database.groups().map(|group| group.uuid).collect();
    let group = maker.one_of(&groups);
    match maker.below(6) {
        0 => database.unknown = content,
        1 => database.root_unknown = content,
        2 => database.meta.unknown = content,
        3 => database.group_mut(group).unwrap().unknown = content,
        _ if entries.is_empty() => {}
        place => {
            let entry = database.entry_mut(maker.one_of(&entries)).unwrap();
            let earlier = entry.history.iter_mut().flat_map(|own| &mut own.versions);
            match earlier.last() {
                Some(version) if place == 4 => version.unknown = content,
                _ => entry.current.unknown = content,
            }
        }
    }
}
