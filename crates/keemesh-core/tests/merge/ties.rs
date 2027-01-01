//! What both sides have changed in the same second, and what differs without a
//! time (SYNC-17a, SYNC-20).
//!
//! There the remote side counts, so the two directions of a merge give different
//! results. This is the only exception from the rule that they do not. Here the
//! ties are settled before the merge, in favour of the remote side: the local
//! one gets a time that is a second earlier or, without a time, the content of
//! the remote one. After that every rule holds again without an exception, and
//! the merge must have the same result as with the ties.

use std::collections::BTreeMap;

use keemesh_core::{
    kdbx::Attachment,
    merge::{Checksum, checksum},
    model::{
        CustomDataItem, Database, Entry, EntryVersion, Group, Inheritable, Meta, Time, Times,
        Unknown, Uuid, Value,
    },
    secret::{SecretBytes, SharedText},
};

use crate::{
    contents::numbers_of_unknown,
    lacking::{Lacks, bare, drop_parts, fill_version},
};

/// Both sides without ties.
pub(crate) struct Settled {
    pub(crate) local: Database,
    /// This one only gets the merged limits for the histories.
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
/// in the histories, without the times of the moves: the settled local version can
/// be one of the earlier ones.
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
    icons(own, remote);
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
    let mut open = vec![&mut own.root];
    while let Some(group) = open.pop() {
        if let Some(other) = remote.group(group.uuid) {
            let place = (&other.times, &other.previous_parent);
            moved(group.uuid, &mut group.times, &group.previous_parent, place);
            let has_other_icon = group.custom_icon() != other.custom_icon();
            settled.has_references |= properties(group, other, &disputed) && has_other_icon;
        }
        for entry in &mut group.entries {
            let Some(other) = remote.entry(entry.uuid()) else {
                continue;
            };
            let own = &mut entry.current;
            let place = (&other.current.times, &other.current.previous_parent);
            moved(own.uuid, &mut own.times, &own.previous_parent, place);
            settled.has_references |= icon_references(entry, other, &disputed);
        }
        open.extend(&mut group.groups);
    }
    settled
}

/// Whether something that has no time of its own follows the settings and is
/// different: unknown content of the database and items of the custom data
/// without a time.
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
    unknown.any(|(own, other)| is_other_unknown(&own, &other))
        || own_items
            .iter()
            .any(|(key, value)| others.get(key).is_some_and(|other| other != value))
}

/// Gives a database without a time of its settings what follows them from the other
/// one.
fn copy_undated(own: &mut Database, other: &Database) {
    let copy = |own: &mut Unknown, other: &Unknown| {
        if is_other_unknown(own, other) {
            own.clone_from(other);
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
    if !is_a_group_missing([own as &Meta, other].map(Meta::recycle_bin), result) {
        block!(recycle_bin_changed: recycle_bin_enabled, recycle_bin);
    }
    let groups = [own as &Meta, other].map(Meta::entry_templates_group);
    if !is_a_group_missing(groups, result) {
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
    for item in own {
        if let Some(other) = others.get(&item.key)
            && is_tie(&item.last_modified, &other.last_modified)
            && item.value != other.value
        {
            // Without a time it follows the settings, which are settled.
            earlier(&mut item.last_modified);
        }
    }
}

fn icons(own: &mut Database, other: &Database) {
    let icons = own.meta.custom_icons.iter_mut();
    for icon in icons.flat_map(|all| &mut all.icons) {
        let other = icon.uuid.and_then(|uuid| other.meta.custom_icon(uuid));
        let Some(other) = other else { continue };
        let is_other = icon.data != other.data
            || is_other_text(icon.name.as_ref(), other.name.as_ref())
            || is_other_unknown(&icon.unknown, &other.unknown);
        if is_tie(&icon.last_modified, &other.last_modified) && is_other {
            if icon.last_modified.get().is_none() {
                *icon = other.clone();
            }
            earlier(&mut icon.last_modified);
        }
    }
}

/// The icons that one side has and the other one has deleted. Other rules say
/// what happens to the references to them.
fn disputed(local: &Database, remote: &Database) -> Vec<Uuid> {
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

/// The same for unknown content. The model does not show more of it than how much
/// it is.
fn is_other_unknown(own: &Unknown, other: &Unknown) -> bool {
    own != other && numbers_of_unknown(own) == numbers_of_unknown(other)
}

/// Whether two groups differ in something that no file lacks, or in the value of
/// something that both have.
fn is_other_group(own: &Group, other: &Group, disputed: &[Uuid]) -> bool {
    let icons = [own, other].map(Group::custom_icon);
    let is_disputed = icons.iter().flatten().any(|icon| disputed.contains(icon));
    let content = |group: &Group| {
        let text = |text: &Option<SharedText>| {
            let text = text.as_ref().map(|text| text.expose().to_owned());
            text.unwrap_or_default()
        };
        let texts = [&group.name, &group.notes, &group.default_auto_type_sequence].map(text);
        let values = [&group.auto_type_enabled, &group.searching_enabled];
        let values = values.map(|value| value.get_or(Inheritable::Inherit));
        let times = group.times.clone().unwrap_or_default();
        let expiry = times.expires.get_or(false).then_some(times.expiry);
        let items = group.custom_data.iter().flat_map(|data| &data.items);
        let mut items: Vec<_> = items
            .map(|item| (text(&item.key), text(&item.value)))
            .collect();
        items.sort_unstable();
        let icon = group.custom_icon().filter(|_| !is_disputed);
        (texts, values, group.icon(), icon, expiry, items)
    };
    let times = |group: &Group| group.times.clone().unwrap_or_default().unknown;
    content(own) != content(other)
        || is_other_text(own.tags.as_ref(), other.tags.as_ref())
        || is_other_unknown(&own.unknown, &other.unknown)
        || is_other_unknown(&times(own), &times(other))
}

/// The properties of a group. The place and the uses are none of them. Returns
/// whether there was a tie.
fn properties(own: &mut Group, other: &Group, disputed: &[Uuid]) -> bool {
    let changed = |group: &Group| group.times.as_ref()?.last_modified.get();
    if changed(own) != changed(other) || !is_other_group(own, other, disputed) {
        return false;
    }
    if let Some(times) = own
        .times
        .as_mut()
        .filter(|own| own.last_modified.get().is_some())
    {
        earlier(&mut times.last_modified);
        return true;
    }
    let mut times = other.times.clone();
    if let Some(own) = &own.times {
        let times = times.get_or_insert_default();
        times.location_changed.clone_from(&own.location_changed);
        times.last_accessed.clone_from(&own.last_accessed);
        times.usage_count.clone_from(&own.usage_count);
    }
    *own = Group {
        entries: std::mem::take(&mut own.entries),
        groups: std::mem::take(&mut own.groups),
        previous_parent: own.previous_parent.clone(),
        expanded: own.expanded.clone(),
        last_top_visible_entry: own.last_top_visible_entry.clone(),
        times,
        ..other.clone()
    };
    true
}

fn changed(version: &EntryVersion) -> Option<Time> {
    version.times.as_ref()?.last_modified.get()
}

/// Earlier versions that differ in nothing but the reference to an icon, apart
/// from what a file can lack. There is no time of the reference. Returns whether
/// there were any.
fn icon_references(own: &mut Entry, other: &Entry, disputed: &[Uuid]) -> bool {
    type Forms = BTreeMap<(Option<Time>, [u8; 32]), Vec<(Checksum, EntryVersion)>>;
    let common = |version: &EntryVersion| {
        let mut bare = bare(version);
        bare.custom_icon = Value::Absent;
        (changed(version), *checksum(&bare).unwrap().as_bytes())
    };
    let forms = |entry: &Entry| {
        let mut forms = Forms::new();
        for version in entry.versions() {
            let forms = forms.entry(common(version)).or_default();
            let checksum = checksum(version).unwrap();
            if !forms.iter().any(|(known, _)| *known == checksum) {
                forms.push((checksum, version.clone()));
            }
        }
        forms
    };
    let newest = changed(&own.current).max(changed(&other.current));
    let is_current = |version: &EntryVersion| {
        [&own.current, &other.current].contains(&version) && changed(version) >= newest
    };
    let (own_forms, other_forms) = (forms(own), forms(other));
    let mut replaced = BTreeMap::new();
    for (common, own) in &own_forms {
        if let ([(_, own)], Some([(_, other)])) =
            (own.as_slice(), other_forms.get(common).map(Vec::as_slice))
            && own.custom_icon != other.custom_icon
            && ![own, other].into_iter().any(is_current)
            && ![own, other].into_iter().any(|version| {
                version
                    .custom_icon()
                    .is_some_and(|icon| disputed.contains(&icon))
            })
        {
            replaced.insert(*common, other.clone());
        }
    }
    let earlier = own.history.iter_mut().flat_map(|own| &mut own.versions);
    for version in earlier.chain([&mut own.current]) {
        if let Some(other) = replaced.get(&common(version)) {
            let own = std::mem::replace(version, other.clone());
            fill_version(version, &own);
            // An attribute of the other reference could be in it.
            version.unknown.clone_from(&other.unknown);
            version.times.clone_from(&own.times);
            version.previous_parent.clone_from(&own.previous_parent);
        }
    }
    !replaced.is_empty()
}
