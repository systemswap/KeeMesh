//! Which earlier versions of an entry the target needs (SYNC-22).
//!
//! The file there can be one that another program writes. The original unites two
//! histories in its own way: it keeps one version for each second, and it removes
//! the oldest ones until the rest is within the limits of its own file, also the
//! last one if that is too large. Whatever it has left out is missing there again
//! after the next time. If that were a reason to write the file, both would write
//! it in turn for ever.
//!
//! So the target needs a version only if it has none of the same second and room
//! for it. All others are on the local side, and they go to the target with the
//! next file that is written for another reason.
//!
//! A version that has lost in this very merge is always needed. Nobody at the target
//! has seen it yet, and it may hold a new password.

use std::collections::HashSet;

use super::{Log, versions::Key};
use crate::{
    edit::{HistoryLimits, size_with_standard_fields},
    error::Result,
    memory::{add, push},
    model::{EntryVersion, Time, Uuid},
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
}

/// A version that could be at the target.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Candidate {
    time: Option<Time>,
    is_missing: bool,
    size: u64,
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
        let mut candidates = Vec::new();
        for (key, version) in self.versions {
            add(&mut keys, *key)?;
            add(&mut seconds, key.time)?;
            push(&mut candidates, Candidate::new(key, version, false))?;
        }
        for (key, version) in merged {
            if losers.0.contains(&(self.entry, *key)) && !keys.contains(key) {
                return Ok(false);
            }
            if add(&mut seconds, key.time)? {
                push(&mut candidates, Candidate::new(key, version, true))?;
            }
        }
        candidates.sort_unstable();
        let newest_first = candidates.iter().rev();
        let number = self.limits.newest(newest_first.clone().map(|own| own.size));
        let has_all = !{ newest_first }.take(number).any(|own| own.is_missing);
        Ok(has_all)
    }
}

impl Candidate {
    fn new(key: &Key, version: &EntryVersion, is_missing: bool) -> Self {
        Self {
            time: key.time,
            is_missing,
            size: size_with_standard_fields(version),
        }
    }
}
