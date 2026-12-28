//! What of the merged database a side does not have yet (SYNC-22).
//!
//! The comparison knows nothing about how the merge came to its result. It
//! looks at the result and at each side as they are, so it also notices what a
//! rule of the merge did not intend.

use std::collections::{HashMap, HashSet};

use super::{
    Change, Changes, ObjectChange, ObjectKind,
    encoding::Digester,
    meta::are_same_settings,
    side::{Both, Index, Placed},
    versions::key,
};
use crate::{
    edit::is_same_content,
    error::Result,
    memory::{push, try_collect},
    model::{CustomIcons, Entry, EntryVersion, Group, NOTHING, Time, Unknown, Uuid},
};

/// What a side lacks or has in an older form. `unchanged` are the entries that
/// it has exactly as they are in the result.
pub(super) fn changes(
    merged: &Index<'_>,
    side: &Index<'_>,
    unchanged: &HashSet<Uuid>,
    digester: &mut Digester,
) -> Result<Changes> {
    let mut changes = Changes::default();
    let mut note = |uuid: Uuid, kind: ObjectKind, change: Change| {
        push(&mut changes.objects, ObjectChange { uuid, kind, change })
    };
    let mut others = false;
    for group in merged.database.groups() {
        let (uuid, kind) = (group.uuid, ObjectKind::Group);
        match placed(&merged.groups, &side.groups, uuid) {
            Some((own, known)) => {
                let is_changed = !is_same_group(own.object, known.object, digester)?;
                note_all(uuid, kind, is_changed, own, known, &mut note, &mut others)?;
            }
            None => note(uuid, kind, Change::New)?,
        }
        for entry in &group.entries {
            let (uuid, kind) = (entry.uuid(), ObjectKind::Entry);
            let Some((own, known)) = placed(&merged.entries, &side.entries, uuid) else {
                note(uuid, kind, Change::New)?;
                continue;
            };
            let (left, right) = (&own.object.current, &known.object.current);
            let is_same = unchanged.contains(&uuid);
            let is_changed = !is_same && !is_same_version(left, right, digester)?;
            note_all(uuid, kind, is_changed, own, known, &mut note, &mut others)?;
            others = others || !is_same && !are_same_histories(own.object, known.object, digester)?;
        }
    }
    for group in side.database.groups() {
        if !merged.groups.contains_key(&group.uuid) {
            note(group.uuid, ObjectKind::Group, Change::Deleted)?;
        }
        for entry in &group.entries {
            if !merged.entries.contains_key(&entry.uuid()) {
                note(entry.uuid(), ObjectKind::Entry, Change::Deleted)?;
            }
        }
    }
    changes.others = others || !are_others_same(merged, side, digester)?;
    Ok(changes)
}

type Pair<'p, T> = (Placed<'p, T>, Placed<'p, T>);

fn placed<'p, T>(
    merged: &HashMap<Uuid, Placed<'p, T>>,
    side: &HashMap<Uuid, Placed<'p, T>>,
    uuid: Uuid,
) -> Option<Pair<'p, T>> {
    Some((*merged.get(&uuid)?, *side.get(&uuid)?))
}

/// Notes what is different in an object that both have.
fn note_all<T: Located>(
    uuid: Uuid,
    kind: ObjectKind,
    is_changed: bool,
    own: Placed<'_, T>,
    known: Placed<'_, T>,
    note: &mut impl FnMut(Uuid, ObjectKind, Change) -> Result<()>,
    others: &mut bool,
) -> Result<()> {
    if is_changed {
        note(uuid, kind, Change::Changed)?;
    }
    if own.parent != known.parent {
        note(uuid, kind, Change::Moved)?;
    } else if own.object.moved() != known.object.moved() {
        *others = true;
    }
    Ok(())
}

trait Located {
    /// When the object was moved the last time.
    fn moved(&self) -> Option<Time>;
}

impl Located for Group {
    fn moved(&self) -> Option<Time> {
        self.times.as_ref()?.location_changed.get()
    }
}

impl Located for Entry {
    fn moved(&self) -> Option<Time> {
        self.current.times.as_ref()?.location_changed.get()
    }
}

fn is_same_group(left: &Group, right: &Group, digester: &mut Digester) -> Result<bool> {
    Ok(key(left, digester)? == key(right, digester)?)
}

fn is_same_version(
    left: &EntryVersion,
    right: &EntryVersion,
    digester: &mut Digester,
) -> Result<bool> {
    if left == right {
        return Ok(true);
    }
    // The checksum does not count the marks for protection.
    Ok(key(left, digester)? == key(right, digester)? && is_same_content(left, right)?)
}

/// Whether two histories have the same versions, in any order.
fn are_same_histories(left: &Entry, right: &Entry, digester: &mut Digester) -> Result<bool> {
    if left.history == right.history {
        return Ok(true);
    }
    let histories = Both {
        local: left,
        remote: right,
    };
    let unknown = histories.map(|entry| unknown(entry.history.as_ref(), |own| &own.unknown));
    if !unknown.is_same() {
        return Ok(false);
    }
    let versions = histories.try_map(|entry| {
        let versions = entry.earlier_versions().iter();
        let versions = versions.map(|version| Ok((key(version, digester)?, version)));
        let mut versions = try_collect(versions)?;
        // Of several with the same key always the same one is left.
        versions.sort_unstable();
        versions.dedup_by_key(|(key, _)| *key);
        Ok(versions)
    })?;
    if versions.local.len() != versions.remote.len() {
        return Ok(false);
    }
    for ((key, own), (other_key, other)) in versions.local.iter().zip(&versions.remote) {
        if key != other_key || !is_same_content(own, other)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Compares everything that is not a group and not an entry.
fn are_others_same(merged: &Index<'_>, side: &Index<'_>, digester: &mut Digester) -> Result<bool> {
    let databases = Both {
        local: merged.database,
        remote: side.database,
    };
    let is_same_document = databases
        .map(|database| {
            let deleted = unknown(database.deleted_objects.as_ref(), |own| &own.unknown);
            (&database.unknown, &database.root_unknown, deleted)
        })
        .is_same();
    let has_same_records = merged.records.len() == side.records.len()
        && merged.records.iter().all(|(uuid, record)| {
            side.records.get(uuid).is_some_and(|other| {
                other.deleted.get() == record.deleted.get() && other.unknown == record.unknown
            })
        });
    if !is_same_document || !has_same_records {
        return Ok(false);
    }
    let meta = databases.map(|database| &database.meta);
    let icons = meta.map(|meta| meta.custom_icons.as_ref());
    Ok(icons.is_same_or(digester)? && are_same_settings(&meta, digester)?)
}

/// What is unknown at a place. Nothing is the same as no place for it.
fn unknown<T>(place: Option<&T>, unknown: impl Fn(&T) -> &Unknown) -> &Unknown {
    place.map_or(&NOTHING, unknown)
}

impl Both<Option<&CustomIcons>> {
    fn is_same_or(self, digester: &mut Digester) -> Result<bool> {
        if self.is_same() {
            return Ok(true);
        }
        let unknown = self.map(|icons| unknown(icons, |own| &own.unknown));
        let keys = self.try_map(|icons| {
            let icons = icons.iter().flat_map(|all| &all.icons);
            let keys =
                icons.map(|icon| Ok((icon.uuid, icon.last_modified.get(), digester.icon(icon)?)));
            let mut keys = try_collect(keys)?;
            keys.sort_unstable();
            Ok(keys)
        })?;
        Ok(unknown.is_same() && keys.is_same())
    }
}
