//! What of the merged database a side does not have yet (SYNC-22).
//!
//! The comparison knows nothing about how the merge came to its result. It
//! looks at the result and at each side as they are, so it also notices what a
//! rule of the merge did not intend.
//!
//! # What the target may lack
//!
//! The local side has to have everything. The file at the target can be one that
//! another program writes, and what that program cannot hold or leaves out will
//! be missing there again after the next time. If that were a reason to write
//! the file, both would write it in turn for ever, although nobody changes
//! anything. So these differences alone are none:
//!
//! * the target lacks something that `fuller` lists,
//! * it lacks an earlier version of an entry that it does not need, see `target`,
//! * it has other limits for the histories, or it does not know that the master key
//!   was changed.
//!
//! The local side keeps all of it, and it goes to the target with the next file
//! that is written for another reason. Until then it is nowhere else, so
//! [`is_complete`] says whether the other side lacks anything at all.
//!
//! On no side it matters how often and when an object was used, and where an entry
//! was when an earlier version of it was the current one. Nobody can see or restore
//! that, and programs set it differently.

use std::collections::{HashMap, HashSet};

use super::{
    Change, Changes, Checksum, ObjectChange, ObjectKind,
    encoding::Digester,
    fuller::{fill_icon, fill_unknown},
    meta::has_all_settings,
    side::{Both, Index, Placed, Side},
    target::{Losers, Target},
    versions::{Versioned, changed, key},
};
use crate::{
    edit::{HistoryLimits, is_same_content},
    error::Result,
    memory::{insert, push, try_collect},
    model::{
        CustomIcon, CustomIcons, Entry, EntryVersion, Group, NOTHING, Time, Unknown, Uuid, Value,
    },
};

/// What a side lacks or has in an older form. `unchanged` are the entries that
/// it has exactly as they are in the result.
///
/// # Errors
///
/// [`crate::Error::OutOfMemory`].
pub(super) fn changes(
    merged: &Index<'_>,
    (side, known): (Side, &Index<'_>),
    unchanged: &HashSet<Uuid>,
    losers: &Losers,
    digester: &mut Digester,
) -> Result<Changes> {
    let mut comparison = Comparison {
        merged,
        known,
        is_target: side == Side::Remote,
        digester,
        changes: Changes::default(),
    };
    comparison.compare_objects(unchanged, losers)?;
    let others = comparison.changes.others || !comparison.has_all_others()?;
    comparison.changes.others = others;
    Ok(comparison.changes)
}

/// Whether a side has everything that is in the result, also what is no reason to
/// write a file.
///
/// # Errors
///
/// [`crate::Error::OutOfMemory`].
pub(super) fn is_complete(
    merged: &Index<'_>,
    known: &Index<'_>,
    unchanged: &HashSet<Uuid>,
    digester: &mut Digester,
) -> Result<bool> {
    // The local side is the one that may lack nothing.
    let side = (Side::Local, known);
    Ok(changes(merged, side, unchanged, &Losers::default(), digester)?.is_empty())
}

struct Comparison<'c, 'd> {
    merged: &'c Index<'d>,
    known: &'c Index<'d>,
    /// Whether this is about the file at the target, see above.
    is_target: bool,
    digester: &'c mut Digester,
    changes: Changes,
}

impl Comparison<'_, '_> {
    fn note(&mut self, uuid: Uuid, kind: ObjectKind, change: Change) -> Result<()> {
        push(
            &mut self.changes.objects,
            ObjectChange { uuid, kind, change },
        )
    }

    fn compare_objects(&mut self, unchanged: &HashSet<Uuid>, losers: &Losers) -> Result<()> {
        let (merged, side) = (self.merged, self.known);
        for group in merged.database.groups() {
            let (uuid, kind) = (group.uuid, ObjectKind::Group);
            match placed(&merged.groups, &side.groups, uuid) {
                Some((own, known)) => {
                    let is_changed = !self.has_group(own.object, known.object)?;
                    self.note_all(uuid, kind, is_changed, own, known)?;
                }
                None => self.note(uuid, kind, Change::New)?,
            }
            for entry in &group.entries {
                let (uuid, kind) = (entry.uuid(), ObjectKind::Entry);
                let Some((own, known)) = placed(&merged.entries, &side.entries, uuid) else {
                    self.note(uuid, kind, Change::New)?;
                    continue;
                };
                let (left, right) = (&own.object.current, &known.object.current);
                let is_same = unchanged.contains(&uuid);
                let is_changed = !is_same && !self.has_version(left, right)?;
                self.note_all(uuid, kind, is_changed, own, known)?;
                if !is_same && !self.has_history(own.object, known.object, losers)? {
                    self.changes.others = true;
                }
            }
        }
        for group in side.database.groups() {
            if !merged.groups.contains_key(&group.uuid) {
                self.note(group.uuid, ObjectKind::Group, Change::Deleted)?;
            }
            for entry in &group.entries {
                if !merged.entries.contains_key(&entry.uuid()) {
                    self.note(entry.uuid(), ObjectKind::Entry, Change::Deleted)?;
                }
            }
        }
        Ok(())
    }

    /// Notes what is different in an object that both have.
    fn note_all<T: Located>(
        &mut self,
        uuid: Uuid,
        kind: ObjectKind,
        is_changed: bool,
        own: Placed<'_, T>,
        known: Placed<'_, T>,
    ) -> Result<()> {
        if is_changed {
            self.note(uuid, kind, Change::Changed)?;
        }
        let (place, known_place) = (own.object.place(), known.object.place());
        if own.parent != known.parent {
            self.note(uuid, kind, Change::Moved)?;
        } else if place.0 != known_place.0 || !self.is_target && place != known_place {
            self.changes.others = true;
        }
        Ok(())
    }
}

/// The objects.
impl Comparison<'_, '_> {
    fn has_group(&mut self, merged: &Group, known: &Group) -> Result<bool> {
        if key(merged, self.digester)? == key(known, self.digester)? {
            return Ok(true);
        }
        match self.filled(merged, known)? {
            Some(known) => Ok(key(merged, self.digester)? == key(&known, self.digester)?),
            None => Ok(false),
        }
    }

    fn has_version(&mut self, merged: &EntryVersion, known: &EntryVersion) -> Result<bool> {
        if is_same_version(merged, known, self.digester)? {
            return Ok(true);
        }
        match self.filled(merged, known)? {
            Some(known) => is_same_version(merged, &known, self.digester),
            None => Ok(false),
        }
    }

    /// The version at the target with everything that the file there can lack.
    fn filled<T: Versioned>(&mut self, merged: &T, known: &T) -> Result<Option<T>> {
        if !self.is_target || changed(merged) != changed(known) {
            return Ok(None);
        }
        let mut filled = known.copy()?;
        filled.fill(merged, self.digester)?;
        Ok(Some(filled))
    }

    /// Whether a side has all earlier versions of an entry that it needs, in any
    /// order.
    fn has_history(&mut self, merged: &Entry, known: &Entry, losers: &Losers) -> Result<bool> {
        if merged.history == known.history {
            return Ok(true);
        }
        let histories = Both {
            local: merged,
            remote: known,
        };
        let unknown = histories.map(|entry| unknown(entry.history.as_ref(), |own| &own.unknown));
        if !self.has_unknown(unknown.local, unknown.remote)? {
            return Ok(false);
        }
        let mut versions = histories.try_map(|entry| {
            let versions = entry.earlier_versions().iter();
            try_collect(versions.map(|version| Ok((key(version, self.digester)?, version))))
        })?;
        if self.is_target {
            let target = Target {
                entry: merged.uuid(),
                versions: &versions.remote,
                limits: HistoryLimits::of(&self.known.database.meta),
                limits_of_merged: HistoryLimits::of(&self.merged.database.meta),
            };
            return target.has_enough(&versions.local, losers);
        }
        for versions in [&mut versions.local, &mut versions.remote] {
            // Of several with the same key always the same one is left.
            versions.sort_unstable();
            versions.dedup_by_key(|(key, _)| *key);
        }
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
}

type Pair<'p, T> = (Placed<'p, T>, Placed<'p, T>);

fn placed<'p, T>(
    merged: &HashMap<Uuid, Placed<'p, T>>,
    side: &HashMap<Uuid, Placed<'p, T>>,
    uuid: Uuid,
) -> Option<Pair<'p, T>> {
    Some((*merged.get(&uuid)?, *side.get(&uuid)?))
}

trait Located {
    /// When the object was moved the last time, and the group in which it was before.
    /// Its checksum counts neither of them.
    fn place(&self) -> (Option<Time>, &Value<Uuid>);
}

impl<T: Versioned> Located for T {
    fn place(&self) -> (Option<Time>, &Value<Uuid>) {
        let times = self.times();
        let moved = times.and_then(|times| times.location_changed.get());
        (moved, self.previous_parent())
    }
}

impl Located for Entry {
    fn place(&self) -> (Option<Time>, &Value<Uuid>) {
        self.current.place()
    }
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

/// Everything that is not a group and not an entry.
impl Comparison<'_, '_> {
    fn has_all_others(&mut self) -> Result<bool> {
        let (merged, known) = (self.merged.database, self.known.database);
        let deleted = [merged, known]
            .map(|own| unknown(own.deleted_objects.as_ref(), |deleted| &deleted.unknown));
        Ok(self.has_unknown(&merged.unknown, &known.unknown)?
            && self.has_unknown(&merged.root_unknown, &known.root_unknown)?
            && self.has_unknown(deleted[0], deleted[1])?
            && self.has_records()?
            && self.has_icons(
                merged.meta.custom_icons.as_ref(),
                known.meta.custom_icons.as_ref(),
            )?
            && has_all_settings(&merged.meta, &known.meta, self.is_target, self.digester)?)
    }

    fn has_unknown(&mut self, merged: &Unknown, known: &Unknown) -> Result<bool> {
        has_unknown(merged, known, self.is_target, self.digester)
    }

    fn has_records(&mut self) -> Result<bool> {
        if self.merged.records.len() != self.known.records.len() {
            return Ok(false);
        }
        for (uuid, record) in &self.merged.records {
            let Some(known) = self.known.records.get(uuid) else {
                return Ok(false);
            };
            if known.deleted.get() != record.deleted.get()
                || !self.has_unknown(&record.unknown, &known.unknown)?
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn has_icons(
        &mut self,
        merged: Option<&CustomIcons>,
        known: Option<&CustomIcons>,
    ) -> Result<bool> {
        if merged == known {
            return Ok(true);
        }
        let lists = [merged, known].map(|icons| unknown(icons, |own| &own.unknown));
        if !self.has_unknown(lists[0], lists[1])? {
            return Ok(false);
        }
        let mut wanted = HashMap::new();
        for icon in merged.iter().flat_map(|all| &all.icons) {
            if let Some(uuid) = icon.uuid {
                insert(&mut wanted, uuid, icon)?;
            }
        }
        let mut keys = |icons: Option<&CustomIcons>, is_filled: bool| {
            let mut keys = Vec::new();
            for icon in icons.iter().flat_map(|all| &all.icons) {
                let wanted = icon.uuid.and_then(|uuid| wanted.get(&uuid));
                let key = match wanted {
                    Some(wanted) if is_filled => {
                        let mut icon = icon.copy()?;
                        fill_icon(&mut icon, wanted, self.digester)?;
                        key_of_icon(&icon, self.digester)?
                    }
                    _ => key_of_icon(icon, self.digester)?,
                };
                push(&mut keys, key)?;
            }
            keys.sort_unstable();
            Ok(keys)
        };
        Ok(keys(merged, false)? == keys(known, self.is_target)?)
    }
}

type IconKey = (Option<Uuid>, Option<Time>, Checksum);

fn key_of_icon(icon: &CustomIcon, digester: &mut Digester) -> Result<IconKey> {
    Ok((icon.uuid, icon.last_modified.get(), digester.icon(icon)?))
}

/// What is unknown at a place. Nothing is the same as no place for it.
fn unknown<T>(place: Option<&T>, unknown: impl Fn(&T) -> &Unknown) -> &Unknown {
    place.map_or(&NOTHING, unknown)
}

/// Whether a side has the unknown content of the result. The target may lack
/// some, but what it has must be the same.
pub(super) fn has_unknown(
    merged: &Unknown,
    known: &Unknown,
    is_target: bool,
    digester: &mut Digester,
) -> Result<bool> {
    if merged == known {
        return Ok(true);
    }
    if !is_target {
        return Ok(false);
    }
    let mut filled = known.copy()?;
    fill_unknown(&mut filled, merged, digester)?;
    Ok(filled == *merged)
}
