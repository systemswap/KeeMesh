//! Which earlier versions of an entry the target needs (SYNC-22).
//!
//! The file there can be one that another program writes. The original unites two
//! histories in its own way: it removes the oldest versions until the rest is within
//! the limits, also the last one if that is too large, and it keeps one version for
//! each second. Whatever it has left out is
//! missing there again after the next time. If that were a reason to write the
//! file, both would write it in turn for ever.
//!
//! So the target needs a version only if it has none of the same second, and only if
//! the version would stay there. All others are on the local side, and they go to
//! the target with the next file that is written for another reason.
//!
//! Whether it would stay is found out in the way of the original. First it opens the
//! merged file and shortens the histories by the limits of that file. Two versions of
//! one second take the room of two then, and the one that comes first in the file goes
//! first. After that it adds what is left to its own history, which is the one that the
//! target has now, and shortens that by its own limits. Its own versions can be ones
//! that this program has given up because their times are later than the last change.
//!
//! A version that has lost in this very merge is always needed. Nobody at the target
//! has seen it yet, and it may hold a new password.

use std::collections::HashSet;

use super::{Log, versions::Key};
use crate::{
    edit::{HistoryLimits, size_with_standard_fields},
    error::Result,
    memory::{add, collect, push},
    model::{EntryVersion, Uuid},
};

/// The versions that have lost in a merge and are in the history now, with
/// their entries.
#[derive(Default)]
pub(super) struct Losers(HashSet<(Uuid, Key)>);

impl Losers {
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub(super) fn of(log: &Log) -> Result<Self> {
        let mut losers = HashSet::new();
        let possible = &log.possibly_changed_on_both_sides;
        for lost in log.changed_on_both_sides.iter().chain(possible) {
            let key = Key {
                time: lost.modified,
                checksum: lost.checksum,
            };
            add(&mut losers, (lost.entry, key))?;
        }
        Ok(Self(losers))
    }
}

/// The history of an entry at the target.
pub(super) struct Target<'t> {
    pub(super) entry: Uuid,
    /// The versions in the order of the file, with their keys.
    pub(super) versions: &'t [(Key, &'t EntryVersion)],
    pub(super) limits: HistoryLimits,
    /// The limits of the merged database.
    pub(super) limits_of_merged: HistoryLimits,
}

impl Target<'_> {
    /// Whether the target has all versions of the merged history that it needs.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub(super) fn has_enough(
        &self,
        merged: &[(Key, &EntryVersion)],
        losers: &Losers,
    ) -> Result<bool> {
        let mut keys = HashSet::new();
        let mut seconds = HashSet::new();
        // Of several from one second the original keeps its last one.
        let mut united = Vec::new();
        for own in self.versions.iter().rev() {
            add(&mut keys, own.0)?;
            if add(&mut seconds, own.0.time)? {
                push(&mut united, *own)?;
            }
        }
        let has_lost = |key: &Key| losers.0.contains(&(self.entry, *key));
        let is_new = |(key, _): &(Key, _)| has_lost(key) && !keys.contains(key);
        if merged.iter().any(is_new) {
            return Ok(false);
        }
        // Mostly there is one of each second, and no size has to be computed.
        if merged.iter().all(|(key, _)| seconds.contains(&key.time)) {
            return Ok(true);
        }
        // Of several from a second that is new to it, it takes the first one.
        let mut added = HashSet::new();
        for own in newest(merged, self.limits_of_merged)? {
            if !seconds.contains(&own.0.time) && add(&mut added, own.0.time)? {
                push(&mut united, own)?;
            }
        }
        let staying = newest(&united, self.limits)?;
        Ok(!staying.iter().any(|(key, _)| added.contains(&key.time)))
    }
}

/// What is left of a history if the oldest versions go until the rest is within the
/// limits, from the oldest one to the newest one. Of two from the same second the one
/// that comes first goes first.
fn newest<'v>(
    versions: &[(Key, &'v EntryVersion)],
    limits: HistoryLimits,
) -> Result<Vec<(Key, &'v EntryVersion)>> {
    let mut by_age = collect(versions.iter().zip(0usize..))?;
    by_age.sort_unstable_by_key(|((key, _), place)| (key.time, *place));
    let newest_first = by_age.iter().rev();
    let sizes = newest_first.map(|((_, version), _)| size_with_standard_fields(version));
    let left_out = by_age.len().saturating_sub(limits.newest(sizes));
    collect(by_age.iter().skip(left_out).map(|(own, _)| **own))
}
