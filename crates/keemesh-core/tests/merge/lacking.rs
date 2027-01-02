//! What a file can lack although nobody has taken it away, as a list that knows
//! nothing of the merge.

use std::collections::BTreeMap;

use keemesh_core::{
    edit::estimated_size,
    model::{
        CustomData, Database, EntryVersion, Group, Meta, Time, Times, Unknown, Uuid, Value,
        field_name,
    },
};

use crate::{
    contents::numbers_of_unknown,
    ties::{is_other_unknown, united},
};

/// Which of these parts a program leaves out when it saves a file.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Lacks {
    /// Unknown elements and attributes.
    pub(crate) unknown: bool,
    /// What came with version 4.1 of the format.
    pub(crate) newer: bool,
}

/// Another program has saved the file. It leaves out what it cannot hold, and no
/// time tells that.
pub(crate) fn drop_parts(database: &mut Database, lacks: Lacks) {
    if lacks.unknown {
        database.unknown = Unknown::default();
        database.root_unknown = Unknown::default();
        let meta = &mut database.meta;
        meta.unknown = Unknown::default();
        if let Some(settings) = &mut meta.memory_protection {
            settings.unknown = Unknown::default();
        }
        if let Some(icons) = &mut meta.custom_icons {
            icons.unknown = Unknown::default();
            for icon in &mut icons.icons {
                icon.unknown = Unknown::default();
            }
        }
        if let Some(deleted) = &mut database.deleted_objects {
            deleted.unknown = Unknown::default();
            for record in &mut deleted.objects {
                record.unknown = Unknown::default();
            }
        }
    }
    if lacks.newer {
        let icons = database.meta.custom_icons.iter_mut();
        for icon in icons.flat_map(|all| &mut all.icons) {
            forget(&mut icon.unknown, icon.name.is_some());
            forget(&mut icon.unknown, !icon.last_modified.is_absent());
            icon.name = None;
            icon.last_modified = Value::Absent;
        }
    }
    drop_from_data(database.meta.custom_data.as_mut(), lacks);
    let mut open = vec![&mut database.root];
    while let Some(group) = open.pop() {
        if lacks.newer {
            let has_place = !group.previous_parent.is_absent();
            forget(&mut group.unknown, group.tags.is_some() || has_place);
            group.tags = None;
            group.previous_parent = Value::Absent;
        }
        if lacks.unknown {
            group.unknown = Unknown::default();
        }
        drop_from_times(group.times.as_mut(), lacks);
        drop_from_data(group.custom_data.as_mut(), lacks);
        for entry in &mut group.entries {
            drop_from_version(&mut entry.current, lacks);
            if let Some(history) = &mut entry.history {
                if lacks.unknown {
                    history.unknown = Unknown::default();
                }
                let versions = history.versions.iter_mut();
                versions.for_each(|version| drop_from_version(version, lacks));
            }
        }
        open.extend(&mut group.groups);
    }
}

/// A version without anything that a file can lack.
pub(crate) fn bare(version: &EntryVersion) -> EntryVersion {
    let mut bare = version.clone();
    let everything = Lacks {
        unknown: true,
        newer: true,
    };
    drop_from_version(&mut bare, everything);
    bare
}

/// The attributes of a value are gone with it. The model does not show which ones
/// they are.
fn forget(unknown: &mut Unknown, has_value: bool) {
    if has_value {
        *unknown = Unknown::default();
    }
}

fn drop_from_version(version: &mut EntryVersion, lacks: Lacks) {
    if lacks.newer {
        let has_place = !version.previous_parent.is_absent();
        let has_quality = !version.quality_check.is_absent();
        forget(&mut version.unknown, has_quality || has_place);
        version.quality_check = Value::Absent;
        version.previous_parent = Value::Absent;
    }
    drop_from_times(version.times.as_mut(), lacks);
    drop_from_data(version.custom_data.as_mut(), lacks);
    if !lacks.unknown {
        return;
    }
    version.unknown = Unknown::default();
    for field in &mut version.fields {
        field.unknown = Unknown::default();
    }
    for file in &mut version.attachments {
        file.unknown = Unknown::default();
    }
    if let Some(auto_type) = &mut version.auto_type {
        auto_type.unknown = Unknown::default();
        for association in &mut auto_type.associations {
            association.unknown = Unknown::default();
        }
    }
}

fn drop_from_times(times: Option<&mut Times>, lacks: Lacks) {
    if let Some(times) = times.filter(|_| lacks.unknown) {
        times.unknown = Unknown::default();
    }
}

fn drop_from_data(data: Option<&mut CustomData>, lacks: Lacks) {
    let Some(data) = data else { return };
    if lacks.unknown {
        data.unknown = Unknown::default();
    }
    for item in &mut data.items {
        if lacks.newer {
            forget(&mut item.unknown, !item.last_modified.is_absent());
            item.last_modified = Value::Absent;
        }
        if lacks.unknown {
            item.unknown = Unknown::default();
        }
    }
}

/// The target with what it may lack of a database that was merged with it. All
/// that is different then would have been a reason to write the file there.
pub(crate) fn filled(target: &Database, full: &Database) -> Database {
    let mut filled = target.clone();
    fill_own_values(&mut filled.meta, &full.meta);
    fill_unknown(&mut filled.unknown, &full.unknown);
    fill_unknown(&mut filled.root_unknown, &full.root_unknown);
    fill_unknown(&mut filled.meta.unknown, &full.meta.unknown);
    let settings = filled.meta.memory_protection.as_mut();
    if let Some((own, other)) = settings.zip(full.meta.memory_protection.as_ref()) {
        fill_unknown(&mut own.unknown, &other.unknown);
    }
    if let Some((own, other)) = filled
        .deleted_objects
        .as_mut()
        .zip(full.deleted_objects.as_ref())
    {
        fill_unknown(&mut own.unknown, &other.unknown);
        let others: BTreeMap<Uuid, _> = other.objects.iter().map(|own| (own.uuid, own)).collect();
        for record in &mut own.objects {
            if let Some(other) = others.get(&record.uuid) {
                fill_unknown(&mut record.unknown, &other.unknown);
            }
        }
    }
    let icons = filled.meta.custom_icons.as_mut();
    if let Some((own, other)) = icons.zip(full.meta.custom_icons.as_ref()) {
        fill_unknown(&mut own.unknown, &other.unknown);
        for icon in &mut own.icons {
            let Some(other) = other.icons.iter().find(|other| other.uuid == icon.uuid) else {
                continue;
            };
            fill(&mut icon.last_modified, &other.last_modified);
            if icon.name.as_ref().is_none_or(|name| name.is_empty()) {
                icon.name.clone_from(&other.name);
            }
            fill_unknown(&mut icon.unknown, &other.unknown);
        }
    }
    fill_data(
        filled.meta.custom_data.as_mut(),
        full.meta.custom_data.as_ref(),
    );
    let mut open = vec![&mut filled.root];
    while let Some(group) = open.pop() {
        if let Some(other) = full.group(group.uuid) {
            fill_group(group, other);
        }
        for entry in &mut group.entries {
            let Some(other) = full.entry(entry.uuid()) else {
                continue;
            };
            fill_version(&mut entry.current, &other.current);
            let others = other.earlier_versions();
            if !has_room_for(
                (entry.earlier_versions(), &target.meta),
                (others, &full.meta),
            ) {
                entry.history.clone_from(&other.history);
            }
        }
        open.extend(&mut group.groups);
    }
    filled
}

/// The values that a program keeps although all other settings are new to it: smaller
/// limits, another way to write the same limit, and that the master key was not changed.
fn fill_own_values(own: &mut Meta, other: &Meta) {
    let no_limit = |limit: Option<u64>| limit.unwrap_or(u64::MAX);
    if no_limit(own.history_max_items()) <= no_limit(other.history_max_items()) {
        own.history_max_items.clone_from(&other.history_max_items);
    }
    if no_limit(own.history_max_size()) <= no_limit(other.history_max_size()) {
        own.history_max_size.clone_from(&other.history_max_size);
    }
    if own.master_key_changed.get() < other.master_key_changed.get() {
        own.master_key_changed.clone_from(&other.master_key_changed);
        let forced = &other.master_key_change_forced_once;
        own.master_key_change_forced_once.clone_from(forced);
    }
}

/// Whether the target would keep a version of a second of which it has none, if it got
/// the other history. The program there removes the oldest ones until the rest is within
/// its limits: when it opens the file and when it has added them to its own ones.
fn has_room_for(
    (own, own_limits): (&[EntryVersion], &Meta),
    (others, limits): (&[EntryVersion], &Meta),
) -> bool {
    let shorten = |all: &mut Vec<&EntryVersion>, limits: &Meta| {
        let limits = [limits.history_max_items(), limits.history_max_size()];
        all.sort_by_key(|own| changed(own));
        let is_too_much = |all: &[&EntryVersion]| {
            let sizes = all.iter().map(|version| size_when_saved(version));
            let taken = [u64::try_from(all.len()).unwrap(), sizes.sum()];
            let mut both = taken.into_iter().zip(limits);
            both.any(|(taken, limit)| limit.is_some_and(|limit| taken > limit))
        };
        while is_too_much(all) {
            all.remove(0);
        }
    };
    let has = |all: &[&EntryVersion], time| all.iter().any(|own| changed(own) == time);
    let mut opened: Vec<_> = others.iter().collect();
    shorten(&mut opened, limits);
    let mut united: Vec<&EntryVersion> = Vec::new();
    for version in own.iter().rev().chain(opened) {
        if !has(&united, changed(version)) {
            united.push(version);
        }
    }
    shorten(&mut united, own_limits);
    let own: Vec<_> = own.iter().collect();
    !united.iter().all(|version| has(&own, changed(version)))
}

/// The size with the standard fields, which every program writes.
pub(crate) fn size_when_saved(version: &EntryVersion) -> u64 {
    let mut saved = version.clone();
    for name in field_name::STANDARD {
        if saved.field(name).is_none() {
            saved.set_field(name, "".into(), false);
        }
    }
    estimated_size(&saved)
}

fn changed(version: &EntryVersion) -> Option<Time> {
    version.times.as_ref()?.last_modified.get()
}

fn fill<T: Clone>(own: &mut Value<T>, other: &Value<T>) {
    if own.is_absent() {
        own.clone_from(other);
    }
}

/// Takes the unknown content of the other one if that has everything that this one has.
/// What both have must be the same.
fn fill_unknown(own: &mut Unknown, other: &Unknown) {
    if own == other || is_other_unknown(own, other) {
        return;
    }
    if numbers_of_unknown(&united(own, other, 1)) == numbers_of_unknown(other) {
        own.clone_from(other);
    }
}

fn fill_times(own: &mut Option<Times>, other: &Option<Times>) {
    if let Some((own, other)) = own.as_mut().zip(other.as_ref()) {
        fill_unknown(&mut own.unknown, &other.unknown);
    }
}

fn fill_data(own: Option<&mut CustomData>, other: Option<&CustomData>) {
    let Some((own, other)) = own.zip(other) else {
        return;
    };
    fill_unknown(&mut own.unknown, &other.unknown);
    for item in &mut own.items {
        if let Some(other) = other.items.iter().find(|other| other.key == item.key) {
            fill(&mut item.last_modified, &other.last_modified);
            fill_unknown(&mut item.unknown, &other.unknown);
        }
    }
}

fn fill_group(own: &mut Group, other: &Group) {
    if own.tags().unwrap().is_empty() {
        own.tags.clone_from(&other.tags);
    }
    fill(&mut own.previous_parent, &other.previous_parent);
    fill_unknown(&mut own.unknown, &other.unknown);
    fill_times(&mut own.times, &other.times);
    fill_data(own.custom_data.as_mut(), other.custom_data.as_ref());
}

pub(crate) fn fill_version(own: &mut EntryVersion, other: &EntryVersion) {
    if own.is_quality_checked() {
        own.quality_check.clone_from(&other.quality_check);
    }
    fill(&mut own.previous_parent, &other.previous_parent);
    fill_unknown(&mut own.unknown, &other.unknown);
    fill_times(&mut own.times, &other.times);
    fill_data(own.custom_data.as_mut(), other.custom_data.as_ref());
    for field in &mut own.fields {
        if let Some(other) = other.fields.iter().find(|other| other.name == field.name) {
            fill_unknown(&mut field.unknown, &other.unknown);
        }
    }
    for file in &mut own.attachments {
        if let Some(other) = other
            .attachments
            .iter()
            .find(|other| other.name == file.name)
        {
            fill_unknown(&mut file.unknown, &other.unknown);
        }
    }
    if let Some((own, other)) = own.auto_type.as_mut().zip(other.auto_type.as_ref()) {
        fill_unknown(&mut own.unknown, &other.unknown);
        for (own, other) in own.associations.iter_mut().zip(&other.associations) {
            fill_unknown(&mut own.unknown, &other.unknown);
        }
    }
}
