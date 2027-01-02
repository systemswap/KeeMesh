//! Proves that a merge has lost nothing, before anybody uses its result.
//!
//! The proof knows nothing about how the merge came to its result. It only
//! looks at both sides, the result and the log. What fails here is a mistake
//! of this program, whatever the files hold. The merge then ends with an error
//! and everything stays as it was (SYNC-25a): an old state can be merged again,
//! a lost password is gone.

mod forms;
mod objects;
mod settings;
mod unknown;

use std::collections::HashSet;

use super::{
    Checksum, Log, MergeProblem, Merged, compare,
    encoding::Digester,
    side::{Both, Index, Side},
    target::Losers,
    versions::{Versioned, changed},
};
use crate::{
    edit::{HistoryLimits, is_same_content, size_with_standard_fields},
    error::{Error, Result},
    memory::{add, push},
    model::{Database, Entry, EntryVersion, Meta, Time, Times, Uuid, Value},
    xml::{CUSTOM_ICON, LAST_ACCESSED, LOCATION_CHANGED, PREVIOUS_PARENT, PROTECTED, USAGE_COUNT},
};

/// The result of a merge, if the merged database has everything of both sides.
/// This is the only way to it, so no merge can forget the proof (SYNC-25a).
///
/// # Errors
///
/// * [`MergeProblem::NotProven`] if anything is missing in `database` of which
///   `log` does not say so,
/// * [`Error::OutOfMemory`].
pub(super) fn proven(
    sides: &Both<Index<'_>>,
    database: Database,
    log: Log,
    digester: &mut Digester,
) -> Result<Merged> {
    let merged = Index::new(&database)?;
    // Both of the following have to know that, and it takes most of their time.
    let unchanged = sides.as_ref();
    let unchanged = unchanged.try_map(|side| merged.same_entries(side))?;
    prove(sides, &merged, &unchanged, &log, digester)?;
    let losers = Losers::of(&log)?;
    let mut changes = |side| {
        let (known, unchanged) = (sides.get(side), unchanged.get(side));
        compare::changes(&merged, (side, known), unchanged, &losers, digester)
    };
    let changes = Both {
        local: changes(Side::Local)?,
        remote: changes(Side::Remote)?,
    };
    // What is a reason to write the file is missing there in any case.
    let is_remote_complete = changes.remote.is_empty()
        && compare::is_complete(&merged, &sides.remote, &unchanged.remote, digester)?;
    drop(merged);
    Ok(Merged {
        database,
        local: changes.local,
        remote: changes.remote,
        is_remote_complete,
        log,
    })
}

/// Checks what must be true for every merge. `unchanged` are the entries that
/// each side has exactly as they are in the result.
///
/// * Each group, entry and icon of both sides is in the result, or the other
///   side has deleted it later than it was changed or moved, and the result
///   says so.
/// * The current version of each entry of both sides is in the result with
///   everything in it: as the current version or in the history. Otherwise the
///   log says that it is not.
/// * Every earlier version of both sides is there as well, unless the limits of
///   the merged database leave no room for it.
/// * A version of the result can have more than the one of a side, but only what
///   a file can lack although nobody has taken it away, see `forms`.
/// * Every icon that something in the result refers to is there, if one of the
///   sides had it.
/// * Every group has the properties of a side, and every icon the image and the name
///   of one. It is not the side that has certainly changed it earlier.
/// * Every group and entry is where the side with the newer move has it, or the log says
///   that this move was discarded.
/// * Every item of the custom data of the database is there, with a value under the same
///   condition.
/// * Everything is there that this program does not know, wherever both sides can have
///   it.
/// * The last change of the master key is not older than on any side.
/// * No limit for the histories leaves less room than on the local side. The next
///   change of an entry would remove versions otherwise.
///
/// Not checked are the settings of the database that have values which every program
/// knows, and the attributes of known values outside of the entries.
///
/// # Errors
///
/// * [`MergeProblem::NotProven`] if any of this is not the case,
/// * [`Error::OutOfMemory`].
fn prove(
    sides: &Both<Index<'_>>,
    merged: &Index<'_>,
    unchanged: &Both<HashSet<Uuid>>,
    log: &Log,
    digester: &mut Digester,
) -> Result<()> {
    let mut named = HashSet::new();
    let named_in_log = log
        .changed_on_both_sides
        .iter()
        .chain(&log.possibly_changed_on_both_sides);
    for lost in named_in_log.filter(|lost| !lost.is_kept) {
        add(&mut named, (lost.entry, lost.modified))?;
    }
    let mut discarded = HashSet::new();
    for discarded_move in &log.discarded_moves {
        add(&mut discarded, discarded_move.group)?;
    }
    let mut proof = Proof {
        sides,
        merged,
        unchanged,
        named,
        digester,
    };
    let is_proven = proof.has_all_objects(Side::Local)
        && proof.has_all_objects(Side::Remote)
        && proof.has_all_versions(Side::Local)?
        && proof.has_all_versions(Side::Remote)?
        && proof.has_all_used_icons()
        && proof.has_groups_of_a_side()?
        && proof.has_icons_of_a_side()?
        && proof.is_everything_in_place(&discarded)
        && proof.has_custom_data()?
        && proof.has_unknown_of_both()?
        && proof.knows_change_of_master_key()
        && proof.keeps_limits();
    if is_proven {
        Ok(())
    } else {
        Err(Error::Merge(MergeProblem::NotProven))
    }
}

struct Proof<'p, 'd> {
    sides: &'p Both<Index<'d>>,
    merged: &'p Index<'d>,
    unchanged: &'p Both<HashSet<Uuid>>,
    /// The current versions of which the log says that they are not in the
    /// result, with the time of their last change.
    named: HashSet<(Uuid, Option<Time>)>,
    digester: &'p mut Digester,
}

impl Proof<'_, '_> {
    fn has_all_objects(&self, side: Side) -> bool {
        let own = self.sides.get(side);
        let other = self.sides.get(side.other());
        let newest = |times: Option<&Times>| {
            let times = times?;
            times.last_modified.get().max(times.location_changed.get())
        };
        let groups = own.groups.iter().all(|(uuid, group)| {
            self.merged.groups.contains_key(uuid)
                || !other.groups.contains_key(uuid)
                    && self.is_deleted(side, *uuid, newest(group.object.times.as_ref()))
        });
        let entries = own.entries.iter().all(|(uuid, entry)| {
            let times = entry.object.current.times.as_ref();
            self.merged.entries.contains_key(uuid)
                || !other.entries.contains_key(uuid) && self.is_deleted(side, *uuid, newest(times))
        });
        let icons = own.icons.iter().all(|(uuid, icon)| {
            self.merged.icons.contains_key(uuid)
                || !other.icons.contains_key(uuid)
                    && self.is_deleted(side, *uuid, icon.last_modified.get())
        });
        groups && entries && icons
    }

    /// Whether the record of the other side deletes an object of this side
    /// (SYNC-18), and the result has it.
    fn is_deleted(&self, side: Side, uuid: Uuid, changed: Option<Time>) -> bool {
        let time = |index: &Index<'_>| index.records.get(&uuid)?.deleted.get();
        let deleted = time(self.sides.get(side.other()));
        // An object without a time is never deleted, and one that is there
        // although this side has a record of its own came back after it.
        changed.is_some()
            && deleted > changed
            && deleted > time(self.sides.get(side))
            && time(self.merged) >= deleted
    }

    fn has_all_versions(&mut self, side: Side) -> Result<bool> {
        for (uuid, entry) in &self.sides.get(side).entries {
            // Whether it may be missing is said elsewhere.
            if !self.unchanged.get(side).contains(uuid)
                && let Some(merged) = self.merged.entries.get(uuid)
                && !(self.has_current(side, entry.object, merged.object)?
                    && self.has_earlier(side, entry.object, merged.object)?)
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether nothing of the current version of an entry is lost.
    fn has_current(&mut self, side: Side, own: &Entry, merged: &Entry) -> Result<bool> {
        let own = &own.current;
        // Mostly the version is there as it was, and no checksum is needed.
        if merged.versions().any(|version| version == own)
            || self.named.contains(&(own.uuid, changed(own)))
            || self.not_among(&[own], merged, Marks::Joined)?.is_empty()
            || self.holds(&merged.current, own)?
            || self.are_in_fuller_form(side, &[own], merged)?
        {
            return Ok(true);
        }
        // Without a history, a version that the other side has replaced goes
        // like every other one, and its marks go with it.
        let limits = HistoryLimits::of(&self.merged.database.meta);
        let other = self.sides.get(side.other()).entries.get(&own.uuid);
        match other {
            Some(other) if limits.is_no_history() => {
                let missing = self.not_among(&[own], other.object, Marks::Ignored)?;
                Ok(missing.is_empty() || self.is_on_both_sides(side, own, other.object)?)
            }
            _ => Ok(false),
        }
    }

    /// Whether every earlier version of an entry is in the result, unless the
    /// history there has no room for it (KDBX-11).
    fn has_earlier(&mut self, side: Side, own: &Entry, merged: &Entry) -> Result<bool> {
        // Mostly both histories have the same versions in the same order.
        let mut kept = merged.earlier_versions().iter().peekable();
        let mut missing = Vec::new();
        for version in own.earlier_versions() {
            let is_older = |kept: &&EntryVersion| changed(*kept) < changed(version);
            while kept.next_if(is_older).is_some() {}
            if kept.next_if(|kept| *kept == version).is_none() {
                push(&mut missing, version)?;
            }
        }
        if missing.is_empty() {
            return Ok(true);
        }
        let room = Room::left_in(merged, &self.merged.database.meta);
        let mut wanted = Vec::new();
        for version in missing {
            let is_current = changed(version) == changed(&merged.current)
                && self.holds(&merged.current, version)?;
            if !is_current && room.is_enough_for(version) {
                push(&mut wanted, version)?;
            }
        }
        let missing = self.not_among(&wanted, merged, Marks::Joined)?;
        Ok(missing.is_empty() || self.are_in_fuller_form(side, &missing, merged)?)
    }

    /// The wanted versions that are not among the earlier ones of an entry with
    /// the same time and everything in them.
    ///
    /// The checksums only tell which ones to look at. Without them, each version
    /// would be compared with each one of a long history.
    fn not_among<'v>(
        &mut self,
        wanted: &[&'v EntryVersion],
        entry: &Entry,
        marks: Marks,
    ) -> Result<Vec<&'v EntryVersion>> {
        let mut times = HashSet::new();
        for wanted in wanted {
            add(&mut times, changed(*wanted))?;
        }
        let mut known = Vec::new();
        for version in entry.earlier_versions() {
            if times.contains(&changed(version)) {
                push(&mut known, (self.rank(version)?, version))?;
            }
        }
        let mut missing = Vec::new();
        known.sort_unstable_by_key(|(rank, _)| *rank);
        for wanted in wanted {
            if known.is_empty() {
                push(&mut missing, *wanted)?;
                continue;
            }
            let rank = self.rank(wanted)?;
            let is_of_same_key = |place: &usize| {
                let known = known.get(*place);
                known.is_some_and(|(other, _)| other.key() == rank.key())
            };
            let first = known.partition_point(|(other, _)| other.key() < rank.key());
            let same = known.binary_search_by_key(&rank, |(rank, _)| *rank);
            // If the reference to a deleted icon was replaced, the version is
            // among the first ones.
            let place = Some(same.unwrap_or(first)).filter(is_of_same_key);
            // Of several that differ in nothing but the icon it does not show
            // which one it was, so the marks say nothing.
            let has_marks = marks == Marks::Joined && !is_of_same_key(&first.saturating_add(1));
            let is_there = match place.and_then(|place| known.get(place)) {
                Some((_, version)) if has_marks => self.holds(version, wanted)?,
                Some((_, version)) => self.has_content_of(version, wanted)?,
                None => false,
            };
            if !is_there {
                push(&mut missing, *wanted)?;
            }
        }
        Ok(missing)
    }

    fn rank(&mut self, version: &EntryVersion) -> Result<Rank> {
        let icon = version.custom_icon();
        let checksum = version.checksum_without_icon(self.digester)?;
        let attributes = version.unknown.value_attributes(CUSTOM_ICON);
        let with_icon = if icon.is_none() && attributes.is_empty() {
            checksum
        } else {
            version.checksum(self.digester)?
        };
        Ok(Rank {
            time: changed(version),
            checksum,
            has_undisputed_icon: !icon.is_some_and(|icon| self.is_icon_deleted(icon)),
            with_icon,
        })
    }

    /// Whether a version of the result has everything that a version of a side
    /// has, and protects everything that is protected there. The same content at
    /// another time has marks of its own: a user can have taken the protection
    /// away.
    fn holds(&self, merged: &EntryVersion, own: &EntryVersion) -> Result<bool> {
        if merged == own {
            return Ok(true);
        }
        if !self.has_content_of(merged, own)? {
            return Ok(false);
        }
        if changed(merged) != changed(own) {
            return Ok(true);
        }
        let mut with_marks = merged.copy_to_keep()?;
        with_marks.join_marks(own)?;
        Ok(with_marks == *merged)
    }

    /// Whether two versions have the same content. The reference to an icon that
    /// one side has deleted can be another one or gone (SYNC-19a).
    fn has_content_of(&self, merged: &EntryVersion, own: &EntryVersion) -> Result<bool> {
        let icons = [merged.custom_icon(), own.custom_icon()];
        let mut icons = icons.into_iter().flatten();
        let has_icon = !icons.any(|icon| self.is_icon_deleted(icon));
        let content = [merged, own].map(|version| content_of(version, has_icon));
        let [content, own_content] = content;
        is_same_content(&content?, &own_content?)
    }

    /// Whether one side has deleted an icon that the other one still has.
    fn is_icon_deleted(&self, icon: Uuid) -> bool {
        let is_deleted_on = |side: Side| {
            let (own, other) = (self.sides.get(side), self.sides.get(side.other()));
            !own.icons.contains_key(&icon)
                && own.records.contains_key(&icon)
                && other.icons.contains_key(&icon)
        };
        is_deleted_on(Side::Local) || is_deleted_on(Side::Remote)
    }

    fn has_all_used_icons(&self) -> bool {
        let groups = self.merged.groups.values();
        let groups = groups.filter_map(|group| group.object.custom_icon());
        let entries = self.merged.entries.values();
        let versions = entries.flat_map(|entry| entry.object.versions());
        let mut used = groups.chain(versions.filter_map(EntryVersion::custom_icon));
        used.all(|icon| {
            let had = |side: Side| self.sides.get(side).icons.contains_key(&icon);
            self.merged.icons.contains_key(&icon) || !(had(Side::Local) || had(Side::Remote))
        })
    }
}

impl Proof<'_, '_> {
    fn keeps_limits(&self) -> bool {
        let limits = [self.merged, &self.sides.local].map(|side| {
            let meta = &side.database.meta;
            [meta.history_max_items(), meta.history_max_size()]
        });
        let mut both = limits[0].iter().zip(limits[1]);
        // No limit at all is more than every other one.
        both.all(|(merged, own)| merged.is_none() || own.is_some() && own <= *merged)
    }
}

/// What a version must have of the marks for protection of the same version of a
/// side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Marks {
    /// All of them.
    Joined,
    /// Any. Only the content has to be the same.
    Ignored,
}

/// The order in which versions are searched. Among those that differ in nothing
/// but the reference to the icon, one with an icon that a side has deleted is
/// the first. The reference is more than the identifier of the icon: it can have
/// attributes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Rank {
    time: Option<Time>,
    checksum: Checksum,
    has_undisputed_icon: bool,
    with_icon: Checksum,
}

impl Rank {
    fn key(&self) -> (Option<Time>, Checksum) {
        (self.time, self.checksum)
    }
}

/// What the limits of the merged database leave for more versions in a history.
struct Room {
    is_empty: bool,
    has_place: bool,
    /// `None` without a limit.
    size: Option<u64>,
}

impl Room {
    fn left_in(entry: &Entry, meta: &Meta) -> Self {
        let versions = entry.earlier_versions();
        let count = u64::try_from(versions.len()).unwrap_or(u64::MAX);
        let sizes = versions.iter().map(size_with_standard_fields);
        let taken = sizes.fold(0, u64::saturating_add);
        let is_wanted = meta.history_max_items() != Some(0) && meta.history_max_size() != Some(0);
        Self {
            is_empty: versions.is_empty() && is_wanted,
            has_place: meta.history_max_items().is_none_or(|most| count < most),
            size: meta
                .history_max_size()
                .map(|most| most.saturating_sub(taken)),
        }
    }

    /// One version stays whatever its size.
    fn is_enough_for(&self, version: &EntryVersion) -> bool {
        let fits = |size: u64| size_with_standard_fields(version) <= size;
        self.is_empty || (self.has_place && self.size.is_none_or(fits))
    }
}

/// The version with nothing but its content.
///
/// The place and the uses come from the side where they are newer. The marks for
/// protection are compared on their own. All of these can have attributes from
/// other programs, which are no content either.
fn content_of(version: &EntryVersion, has_icon: bool) -> Result<EntryVersion> {
    let mut content = version.copy_to_keep()?;
    if !has_icon {
        content.custom_icon = Value::Absent;
        content.unknown.remove_value_attributes(CUSTOM_ICON);
    }
    content.previous_parent = Value::Absent;
    content.unknown.remove_value_attributes(PREVIOUS_PARENT);
    if let Some(times) = &mut content.times {
        for name in [LOCATION_CHANGED, LAST_ACCESSED, USAGE_COUNT] {
            times.unknown.remove_value_attributes(name);
        }
    }
    content.change_unknown(&mut |unknown| {
        unknown.remove_from_values(PROTECTED);
        Ok(())
    })?;
    for field in &mut content.fields {
        field.protected = false;
    }
    for file in &mut content.attachments {
        file.content = file.content.without_flags();
    }
    Ok(content)
}

#[cfg(test)]
mod tests;
