//! What other programs make of a database without anybody changing anything.

use keemesh_core::{
    edit::estimated_size,
    merge::merge,
    model::{CustomData, Database, Entry, EntryVersion, Group, Time, Unknown, Value},
};

use super::rules::{Used, expected};
use crate::random::without_limits;

fn modified(version: &EntryVersion) -> Option<Time> {
    version.times.as_ref()?.last_modified.get()
}

/// Shortens every history by the limits of the file, as the original does when
/// it opens it and after a merge. It removes the oldest versions, and also the
/// last one if that alone is too large (KDBX-11).
pub(super) fn shorten(database: &mut Database) {
    let meta = &database.meta;
    let (items, size) = (meta.history_max_items(), meta.history_max_size());
    each_entry(database, |entry| {
        let Some(history) = &mut entry.history else {
            return;
        };
        let versions = &mut history.versions;
        let is_too_long = |versions: &[EntryVersion]| {
            let count = u64::try_from(versions.len()).unwrap();
            let taken: u64 = versions.iter().map(estimated_size).sum();
            items.is_some_and(|items| count > items) || size.is_some_and(|size| taken > size)
        };
        while !versions.is_empty() && is_too_long(versions) {
            let times: Vec<_> = versions.iter().map(modified).collect();
            let oldest = times.iter().min().unwrap();
            let oldest = times.iter().position(|time| time == oldest).unwrap();
            versions.remove(oldest);
        }
    });
}

fn each_group(database: &mut Database, mut change: impl FnMut(&mut Group)) {
    let mut open = vec![&mut database.root];
    while let Some(group) = open.pop() {
        change(group);
        open.extend(&mut group.groups);
    }
}

fn each_entry(database: &mut Database, mut change: impl FnMut(&mut Entry)) {
    each_group(database, |group| {
        group.entries.iter_mut().for_each(&mut change)
    });
}

/// Drops what the original does not know when it opens a file.
pub(super) fn drop_unknown(database: &mut Database) {
    database.unknown = Unknown::default();
    database.root_unknown = Unknown::default();
    database.meta.unknown = Unknown::default();
    each_entry(database, |entry| {
        for version in entry.history.iter_mut().flat_map(|own| &mut own.versions) {
            version.unknown = Unknown::default();
        }
        entry.current.unknown = Unknown::default();
    });
    each_group(database, |group| group.unknown = Unknown::default());
}

/// Drops everything that a file of KDBX 4.0 cannot hold, as an older program
/// does when it saves a file. The times stay as they are (KDBX-01).
pub(super) fn drop_newer_parts(database: &mut Database) {
    drop_unknown(database);
    each_entry(database, |entry| {
        let earlier = entry.history.iter_mut().flat_map(|own| &mut own.versions);
        for version in earlier.chain([&mut entry.current]) {
            version.quality_check = Value::Absent;
            version.previous_parent = Value::Absent;
            drop_times(version.custom_data.as_mut());
        }
    });
    each_group(database, |group| {
        group.tags = None;
        group.previous_parent = Value::Absent;
        drop_times(group.custom_data.as_mut());
    });
    drop_times(database.meta.custom_data.as_mut());
    let icons = database.meta.custom_icons.iter_mut();
    for icon in icons.flat_map(|all| &mut all.icons) {
        icon.name = None;
        icon.last_modified = Value::Absent;
    }
}

fn drop_times(data: Option<&mut CustomData>) {
    for item in data.into_iter().flat_map(|data| &mut data.items) {
        item.last_modified = Value::Absent;
    }
}

/// Whether the original writes a database as KDBX 4.1. An earlier version of an
/// entry is no reason for that (KDBX-01).
fn needs_4_1(database: &Database) -> bool {
    let meta = &database.meta;
    let mut icons = meta.custom_icons.iter().flat_map(|all| &all.icons);
    let mut items = meta.custom_data.iter().flat_map(|data| &data.items);
    icons.any(|icon| icon.name.is_some() || icon.last_modified.get().is_some())
        || items.any(|item| item.last_modified.get().is_some())
        || database.groups().any(|group| group.tags.is_some())
        || database
            .entries()
            .any(|entry| !entry.current.is_quality_checked())
}

/// What the original writes into its own file and into the target: it opens
/// both, merges them and shortens the histories by its own limits.
pub(super) fn sync_with_original(own: &Database, target: &Database) -> (Database, Used) {
    let [own, target] = [own, target].map(|file| {
        let mut opened = file.clone();
        drop_unknown(&mut opened);
        shorten(&mut opened);
        opened
    });
    let limits = own.meta.clone();
    let [own, target] = [own, target].map(without_limits);
    let merged = merge(&own, &target).unwrap();
    let (mut made, used) = expected(&own, &target, &merged);
    made.meta.history_max_items = limits.history_max_items;
    made.meta.history_max_size = limits.history_max_size;
    shorten(&mut made);
    if !needs_4_1(&made) {
        each_entry(&mut made, |entry| {
            entry.current.previous_parent = Value::Absent;
            for version in entry.history.iter_mut().flat_map(|own| &mut own.versions) {
                version.previous_parent = Value::Absent;
                version.quality_check = Value::Absent;
            }
        });
        each_group(&mut made, |group| group.previous_parent = Value::Absent);
    }
    (made, used)
}
