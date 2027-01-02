//! Ties of groups and of earlier versions of entries.

use std::collections::BTreeMap;

use keemesh_core::{
    merge::{Checksum, checksum},
    model::{Database, Entry, EntryVersion, Group, Inheritable, Time, Uuid, Value},
    secret::SharedText,
};

use super::{earlier, is_other_text, is_other_unknown};
use crate::lacking::{bare, fill_version};

/// Whether two groups have the same of what a file can lack.
fn has_parts_of(merged: &Group, other: &Group) -> bool {
    let times = |group: &Group| group.times.clone().unwrap_or_default().unknown;
    merged.tags == other.tags
        && merged.unknown == other.unknown
        && merged.custom_data == other.custom_data
        && times(merged) == times(other)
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
pub(super) fn properties(own: &mut Group, others: [Option<&Group>; 2], disputed: &[Uuid]) -> bool {
    let changed = |group: &Group| group.times.as_ref()?.last_modified.get();
    let [Some(other), merged] = others else {
        return false;
    };
    // If the merged group is the one of the other side, the local one has less than this
    // one, which an earlier time does not change, or other values.
    let is_taken = merged.is_some_and(|merged| {
        let icons = [&*own, other].map(Group::custom_icon);
        let is_disputed = icons.iter().flatten().any(|icon| disputed.contains(icon));
        let has_icon = is_disputed || merged.custom_icon() == other.custom_icon();
        has_icon && has_parts_of(merged, other)
    });
    let is_other = is_other_group(own, other, disputed) || is_taken && !has_parts_of(own, other);
    if changed(own) != changed(other) || !is_other {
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
    // Also if it has none: the place and the uses are no properties.
    if times.is_some() || own.times.is_some() {
        let own = own.times.clone().unwrap_or_default();
        let times = times.get_or_insert_default();
        times.location_changed = own.location_changed;
        times.last_accessed = own.last_accessed;
        times.usage_count = own.usage_count;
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

/// Gives the group of the other side what its file lacks, as the merge does in a tie:
/// what the local one has and it has not is no older value. Nothing else may be new.
pub(super) fn fill_properties(other: &mut Group, own: &Group, merged: &Group) {
    // A text that consists of separators names no tag.
    let [known, others, taken] = [own, &*other, merged].map(|group| group.tags().unwrap());
    assert_eq!(taken, if others.is_empty() { known } else { others });
    other.tags.clone_from(&merged.tags);
    other.unknown.clone_from(&merged.unknown);
    other.custom_data.clone_from(&merged.custom_data);
    if let Some(times) = &merged.times {
        let unknown = &mut other.times.get_or_insert_default().unknown;
        unknown.clone_from(&times.unknown);
    }
}

pub(super) fn changed(version: &EntryVersion) -> Option<Time> {
    version.times.as_ref()?.last_modified.get()
}

/// Earlier versions that differ in nothing but the reference to an icon, apart
/// from what a file can lack. There is no time of the reference. Returns whether
/// there were any.
///
/// If they have other values of something that a file can lack, they are two versions,
/// and the result has both.
pub(super) fn icon_references(
    own: &mut Entry,
    other: &Entry,
    result: &Database,
    disputed: &[Uuid],
) -> bool {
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
    let result = result
        .entry(own.uuid())
        .into_iter()
        .flat_map(Entry::versions);
    let kept: Vec<_> = result
        .map(|version| (changed(version), checksum(version).unwrap()))
        .collect();
    let mut replaced = BTreeMap::new();
    for (common, own) in &own_forms {
        if let ([(own_checksum, own)], Some([(_, other)])) =
            (own.as_slice(), other_forms.get(common).map(Vec::as_slice))
            && own.custom_icon != other.custom_icon
            && !kept.contains(&(changed(own), *own_checksum))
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
