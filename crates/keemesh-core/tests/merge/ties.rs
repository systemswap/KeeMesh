//! What both sides have changed in the same second, and what differs without a
//! time (SYNC-17a, SYNC-20).
//!
//! There the remote side counts, so the two directions of a merge give different
//! results. This is the only exception from the rule that they do not. Here the
//! ties are settled before the merge, in favour of the remote side: the local
//! one gets a time that is a second earlier or, without a time, the content of
//! the remote one. After that every rule holds again without an exception, and
//! the merge must have the same result as with the ties.

mod objects;

use std::collections::BTreeMap;

use keemesh_core::{
    kdbx::Attachment,
    merge::{checksum, merge},
    model::{
        CustomDataItem, CustomIcon, Database, EntryVersion, Group, Meta, Time, Times, Unknown,
        Uuid, Value,
    },
    secret::{SecretBytes, SharedText},
};

use self::objects::{changed, fill_properties, icon_references, properties};
use crate::{
    example::{at, uuid},
    lacking::{Lacks, drop_parts},
};

/// Both sides without ties.
pub(crate) struct Settled {
    pub(crate) local: Database,
    /// This one only gets the merged limits for the histories and, if there is a tie,
    /// what its file lacks.
    pub(crate) remote: Database,
    /// The other limits, and what they mean for the comparison.
    pub(crate) limits: Limits,
    /// Whether an object was moved on both sides in the same second.
    pub(crate) has_moves: bool,
    /// Whether a version refers to another icon on each side. The merge can still
    /// find out that it is the same one and take the fuller form of it. The settled
    /// one has other attributes and marks for protection then: the tests cannot give
    /// an attribute to the reference alone.
    pub(crate) has_references: bool,
    /// Whether a group with a tie refers to an icon that one side has deleted. The
    /// merge decides about the icon as in two equal groups, but the settled groups
    /// have other times.
    pub(crate) has_disputed_group: bool,
}

/// What there is to say about the limits for the histories.
///
/// The larger one counts, but if the local settings are newer, the local one does.
/// So the direction makes a difference. Without other limits it makes none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Limits {
    Same,
    /// The merged ones leave at least as much room as those of the remote side.
    Others,
    /// The local ones are newer, and one of them is smaller. What is beyond it at
    /// the target is gone then, but not if the target had this limit already.
    Lower,
}

/// The limits of a database. None is the largest one.
pub(crate) fn limits(database: &Database) -> [u64; 2] {
    let meta = &database.meta;
    [meta.history_max_items(), meta.history_max_size()].map(|limit| limit.unwrap_or(u64::MAX))
}

/// Gives both sides the merged limits if they have others.
fn settle_limits(own: &mut Database, remote: &mut Database, result: &Database) -> Limits {
    let (own_limits, others, merged) = (limits(own), limits(remote), limits(result));
    if own_limits == others {
        return Limits::Same;
    }
    for database in [own, remote] {
        let meta = &mut database.meta;
        let result = &result.meta;
        meta.history_max_items.clone_from(&result.history_max_items);
        meta.history_max_size.clone_from(&result.history_max_size);
    }
    if merged[0] < others[0] || merged[1] < others[1] {
        Limits::Lower
    } else {
        Limits::Others
    }
}

/// A database without what a file can lack, without the marks for protection and,
/// in the histories, without the times of the moves and the uses, which go with them:
/// the settled local version can be one of the earlier ones.
///
/// The checksum decides about the order of versions from the same second, and what is
/// left out here counts for it. So they are in an order without it. A history that is
/// the same on both sides can have a version several times, and here it is there once.
pub(crate) fn without_forms(database: &Database) -> Database {
    let mut database = database.clone();
    let everything = Lacks {
        unknown: true,
        newer: true,
    };
    drop_parts(&mut database, everything);
    let mut open = vec![&mut database.root];
    while let Some(group) = open.pop() {
        for entry in &mut group.entries {
            let earlier = entry.history.iter_mut().flat_map(|own| &mut own.versions);
            let earlier = earlier.map(|version| {
                if let Some(times) = &mut version.times {
                    times.location_changed = Value::Absent;
                    times.last_accessed = Value::Absent;
                    times.usage_count = Value::Absent;
                }
                version
            });
            for version in earlier.chain([&mut entry.current]) {
                for field in &mut version.fields {
                    field.protected = false;
                }
                for file in &mut version.attachments {
                    let content = file.content.data().expose().to_vec();
                    file.content = Attachment::new(SecretBytes::from(content), false);
                }
            }
            if let Some(history) = &mut entry.history {
                let order = |own: &EntryVersion| (changed(own), checksum(own).unwrap());
                history.versions.sort_by_cached_key(order);
                history.versions.dedup_by_key(|own| order(own));
            }
        }
        open.extend(&mut group.groups);
    }
    database
}

/// Settles the ties of a merge with this result.
pub(crate) fn settle(local: &Database, remote: &Database, result: &Database) -> Settled {
    let (mut own, mut other) = (local.clone(), remote.clone());
    let mut settled = Settled {
        limits: settle_limits(&mut own, &mut other, result),
        local: own,
        remote: other,
        has_moves: false,
        has_references: false,
        has_disputed_group: false,
    };
    let own = &mut settled.local;
    if has_other_unknown(own, remote)
        && is_tie(&own.meta.settings_changed, &remote.meta.settings_changed)
    {
        if own.meta.settings_changed.get().is_some() {
            earlier(&mut own.meta.settings_changed);
        } else {
            copy_undated(own, remote);
        }
    }
    settings(&mut own.meta, &remote.meta, result);
    icons(own, &mut settled.remote, result);
    let disputed = disputed(local, remote);
    let parents = [local, remote].map(parents);
    let mut moved = |uuid: Uuid, own: &mut Option<Times>, previous: &Value<Uuid>, other| {
        let (times, other_previous): (&Option<Times>, &Value<Uuid>) = other;
        let is_known = |group: &Value<Uuid>| group.get().is_some_and(|group| !group.is_zero());
        let is_other_place = parents[0].get(&uuid) != parents[1].get(&uuid)
            || (is_known(previous) && is_known(other_previous) && previous != other_previous);
        let time = |times: &Option<Times>| times.as_ref()?.location_changed.get();
        if is_other_place && time(own) == time(times) {
            settled.has_moves = true;
            if let Some(own) = own {
                earlier(&mut own.location_changed);
            }
        }
    };
    let mut ties = Vec::new();
    let mut open = vec![&mut own.root];
    while let Some(group) = open.pop() {
        if let Some(other) = remote.group(group.uuid) {
            let place = (&other.times, &other.previous_parent);
            moved(group.uuid, &mut group.times, &group.previous_parent, place);
            let has_other_icon = group.custom_icon() != other.custom_icon();
            let merged = result.group(group.uuid);
            let is_tie = properties(group, [Some(other), merged], &disputed);
            settled.has_references |= is_tie && has_other_icon;
            let icons = [group.custom_icon(), other.custom_icon()];
            let is_disputed = icons.iter().flatten().any(|icon| disputed.contains(icon));
            settled.has_disputed_group |= is_tie && has_other_icon && is_disputed;
            if let Some(merged) = merged.filter(|_| is_tie) {
                ties.push(merged);
            }
        }
        for entry in &mut group.entries {
            let Some(other) = remote.entry(entry.uuid()) else {
                continue;
            };
            let own = &mut entry.current;
            let place = (&other.current.times, &other.current.previous_parent);
            moved(own.uuid, &mut own.times, &own.previous_parent, place);
            settled.has_references |= icon_references(entry, other, result, &disputed);
            // What is unknown beside the versions has no time. It goes with the current
            // version, or with the remote side if that is the same one.
            let merged = result.entry(other.uuid());
            if changed(&entry.current) == changed(&other.current)
                && let Some(history) = &mut entry.history
                && let Some(merged) = merged.and_then(|entry| entry.history.as_ref())
            {
                history.unknown.clone_from(&merged.unknown);
            }
        }
        open.extend(&mut group.groups);
    }
    for merged in ties {
        let own = local.group(merged.uuid).unwrap();
        let other = settled.remote.group_mut(merged.uuid).unwrap();
        fill_properties(other, own, merged);
    }
    settled
}

/// Whether something that has no time of its own follows the settings and is
/// different: unknown content of the database and items of the custom data
/// without a time. What only one side has is no tie, but the model does not show the
/// names of unknown elements, and an earlier time of the settings changes nothing if
/// there is none.
fn has_other_unknown(own: &Database, other: &Database) -> bool {
    let unknown = |database: &Database| -> Vec<Unknown> {
        let meta = &database.meta;
        let protection = meta.memory_protection.as_ref();
        let icons = meta.custom_icons.as_ref();
        let data = meta.custom_data.as_ref();
        let deleted = database.deleted_objects.as_ref();
        let places = [
            Some(&database.unknown),
            Some(&database.root_unknown),
            Some(&meta.unknown),
            protection.map(|own| &own.unknown),
            icons.map(|own| &own.unknown),
            data.map(|own| &own.unknown),
            deleted.map(|own| &own.unknown),
        ];
        places.map(|own| own.cloned().unwrap_or_default()).into()
    };
    let items = |database: &Database| -> BTreeMap<Option<SharedText>, Option<SharedText>> {
        let items = database.meta.custom_data.iter().flat_map(|own| &own.items);
        let undated = items.filter(|item| item.last_modified.get().is_none());
        undated
            .map(|item| (item.key.clone(), item.value.clone()))
            .collect()
    };
    let (own_items, others) = (items(own), items(other));
    let mut unknown = unknown(own).into_iter().zip(unknown(other));
    unknown.any(|(own, other)| own != other && !own.is_empty() && !other.is_empty())
        || own_items
            .iter()
            .any(|(key, value)| others.get(key).is_some_and(|other| other != value))
}

/// Gives a database without a time of its settings what follows them from the other
/// one.
fn copy_undated(own: &mut Database, other: &Database) {
    let copy = |own: &mut Unknown, other: &Unknown| {
        if is_other_unknown(own, other) {
            *own = united(own, other, -1);
        }
    };
    copy(&mut own.unknown, &other.unknown);
    copy(&mut own.root_unknown, &other.root_unknown);
    copy(&mut own.meta.unknown, &other.meta.unknown);
    let (own, other) = (&mut own.meta.custom_data, &other.meta.custom_data);
    let Some((own, other)) = own.as_mut().zip(other.as_ref()) else {
        return;
    };
    copy(&mut own.unknown, &other.unknown);
    let undated = own.items.iter_mut();
    for item in undated.filter(|item| item.last_modified.get().is_none()) {
        let others = other.items.iter().rev();
        let same = others.filter(|other| other.last_modified.get().is_none());
        if let Some(other) = { same }.find(|other| other.key == item.key) {
            item.value.clone_from(&other.value);
        }
    }
}

/// Whether both have the same time or none.
fn is_tie(own: &Value<Time>, other: &Value<Time>) -> bool {
    own.get() == other.get()
}

fn earlier(time: &mut Value<Time>) {
    if let Some(known) = time.get() {
        *time = Time::from_seconds(known.seconds() - 1).into();
    }
}

/// Whether a tie between two chosen groups is none, because one of the groups is
/// not there any more. Then the other one counts, whatever side it is from.
pub(crate) fn is_a_group_missing(groups: [Option<Uuid>; 2], result: &Database) -> bool {
    let is_there = |group: Uuid| result.group(group).is_some();
    groups[0].map(is_there) == Some(false) && groups[1].map(is_there) == Some(true)
        || groups[1].map(is_there) == Some(false) && groups[0].map(is_there) == Some(true)
}

fn settings(own: &mut Meta, other: &Meta, result: &Database) {
    macro_rules! block {
        ($changed:ident: $($value:ident),*) => {
            let is_other = $(own.$value != other.$value)||*;
            if is_tie(&own.$changed, &other.$changed) && is_other {
                if own.$changed.get().is_none() {
                    $(own.$value.clone_from(&other.$value);)*
                }
                earlier(&mut own.$changed);
            }
        };
    }
    block!(name_changed: name);
    block!(description_changed: description);
    block!(default_user_name_changed: default_user_name);
    // Without a time the local side gets the values of the remote one, but not a group
    // that is gone.
    let bins = [own as &Meta, other].map(Meta::recycle_bin);
    if own.recycle_bin_changed.get().is_none() && is_a_group_missing(bins, result) {
        block!(recycle_bin_changed: recycle_bin_enabled);
    } else {
        block!(recycle_bin_changed: recycle_bin_enabled, recycle_bin);
    }
    let groups = [own as &Meta, other].map(Meta::entry_templates_group);
    if own.entry_templates_group_changed.get().is_some() || !is_a_group_missing(groups, result) {
        block!(entry_templates_group_changed: entry_templates_group);
    }
    // The demand to change the master key once ends when that happens. If only one
    // side knows that, the settings do not decide.
    let keys = [&own.master_key_changed, &other.master_key_changed].map(Value::get);
    let changed = [&own.settings_changed, &other.settings_changed].map(Value::get);
    if keys[0] != keys[1] && keys.into_iter().max() > changed.into_iter().max() {
        block!(settings_changed: maintenance_history_days, colour, memory_protection,
            master_key_change_recommended, master_key_change_forced);
    } else {
        block!(settings_changed: maintenance_history_days, colour, memory_protection,
            master_key_change_recommended, master_key_change_forced,
            master_key_change_forced_once);
    }
    let own = own.custom_data.iter_mut().flat_map(|own| &mut own.items);
    let others = other.custom_data.iter().flat_map(|other| &other.items);
    let others: BTreeMap<_, &CustomDataItem> = others.map(|item| (&item.key, item)).collect();
    let merged = result.meta.custom_data.iter().flat_map(|data| &data.items);
    let merged: BTreeMap<_, &CustomDataItem> = merged.map(|item| (&item.key, item)).collect();
    for item in own {
        if let Some(other) = others.get(&item.key)
            && is_tie(&item.last_modified, &other.last_modified)
            // If one only has more unknown content than the other one, the result has
            // all of it, and there is no tie.
            && (item.value != other.value
                || item.unknown != other.unknown && merged[&item.key].unknown == other.unknown)
        {
            // Without a time it follows the settings, which are settled.
            earlier(&mut item.last_modified);
        }
    }
}

fn icons(own: &mut Database, other: &mut Database, result: &Database) {
    let icons = own.meta.custom_icons.iter_mut();
    let others = other.meta.custom_icons.iter_mut();
    let mut others: Vec<_> = others.flat_map(|all| &mut all.icons).collect();
    for icon in icons.flat_map(|all| &mut all.icons) {
        let Some(uuid) = icon.uuid else { continue };
        let other = others.iter_mut().find(|other| other.uuid == Some(uuid));
        let Some(other) = other else { continue };
        let merged = result.meta.custom_icon(uuid);
        let is_other = icon.data != other.data
            || is_other_text(icon.name.as_ref(), other.name.as_ref())
            || is_other_unknown(&icon.unknown, &other.unknown)
            // If one only has more unknown content than the other one, the result has
            // all of it, and there is no tie.
            || merged == Some(&**other);
        if is_tie(&icon.last_modified, &other.last_modified) && is_other {
            if let Some(merged) = merged {
                let name = |icon: &CustomIcon| {
                    let name = icon.name.as_ref().map(|name| name.expose().to_owned());
                    name.unwrap_or_default()
                };
                let [known, others] = [&*icon, &**other].map(name);
                assert_eq!(name(merged), if others.is_empty() { known } else { others });
                other.name.clone_from(&merged.name);
                // It is the same, but one file can have a text there that is no time.
                other.last_modified.clone_from(&merged.last_modified);
                other.unknown.clone_from(&merged.unknown);
            }
            if icon.last_modified.get().is_none() {
                *icon = other.clone();
            }
            earlier(&mut icon.last_modified);
        }
    }
}

/// The icons that one side has and the other one has deleted. Other rules say
/// what happens to the references to them.
pub(crate) fn disputed(local: &Database, remote: &Database) -> Vec<Uuid> {
    let icons = |database: &Database| -> Vec<Uuid> {
        let icons = database.meta.custom_icons.iter().flat_map(|all| &all.icons);
        icons.filter_map(|icon| icon.uuid).collect()
    };
    let only = |own: &Database, other: &Database| {
        let mut own = icons(own);
        let records = other.deleted_objects.iter().flat_map(|all| &all.objects);
        let records: Vec<Uuid> = records.map(|record| record.uuid).collect();
        own.retain(|icon| other.meta.custom_icon(*icon).is_none() && records.contains(icon));
        own
    };
    [only(local, remote), only(remote, local)].concat()
}

fn parents(database: &Database) -> BTreeMap<Uuid, Uuid> {
    let groups = database.groups();
    let inner = groups.flat_map(|group| {
        let entries = group.entries.iter().map(|entry| entry.uuid());
        let groups = group.groups.iter().map(|group| group.uuid);
        entries.chain(groups).map(|uuid| (uuid, group.uuid))
    });
    inner.collect()
}

/// Whether two texts are different, and none of them is only missing.
fn is_other_text(own: Option<&SharedText>, other: Option<&SharedText>) -> bool {
    let is_there = |text: Option<&SharedText>| text.is_some_and(|text| !text.expose().is_empty());
    is_there(own) && is_there(other) && own != other
}

/// The same for unknown content: whether both have something with the same name and
/// another content, so that it makes a difference which side counts.
pub(crate) fn is_other_unknown(own: &Unknown, other: &Unknown) -> bool {
    let is_there = own != other && !own.is_empty() && !other.is_empty();
    is_there && united(own, other, 1) != united(own, other, -1)
}

/// The unknown content of both sides, as the merge unites it if the settings of this
/// side are newer by this many seconds. The model does not show more of unknown
/// content than how much it is. It lies beside everything that has known values: their
/// attributes go where the value goes.
pub(crate) fn united(own: &Unknown, other: &Unknown, newer: i64) -> Unknown {
    let with = |unknown: &Unknown, changed: i64| {
        let mut database = Database::new(Group::with_uuid(uuid(1)));
        database.unknown.clone_from(unknown);
        database.meta.settings_changed = at(changed).into();
        database
    };
    let merged = merge(&with(own, newer), &with(other, 0)).unwrap();
    merged.database.unknown
}
