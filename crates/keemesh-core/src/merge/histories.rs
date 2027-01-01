//! The united history of an entry that both sides have (SYNC-16, KDBX-11).
//!
//! # Which versions stay
//!
//! All versions of both sides come together, each one once. Then the limits of
//! the merged database apply: the newest versions stay, as many as fit. A
//! version whose time is later than that of the current version comes from a
//! clock that ran ahead. Its time says nothing, so it goes first, together with
//! those without a time.
//!
//! Three kinds of versions stay in any case, unless a limit is zero:
//!
//! * the losing current version. Nobody on the other side has seen it, and it
//!   may hold a new password.
//! * the version that was replaced last on each side. It would be the last to
//!   go there as well.
//! * versions beyond the limits that a side has already with the same current
//!   version. They are there because of an earlier merge, unless the limits of
//!   this side leave more room than the merged ones.
//!
//! They come on top of the limits. If they took the place of others, the next
//! merge would find these others again at the other device, take them back, and
//! two devices would never agree. The next change of the entry shortens the
//! history as usual.
//!
//! A history can hold the same version several times. If the entry is not the same
//! on both sides anyway, the merged history has each version once.

use std::collections::HashSet;

use super::{
    encoding::Digester,
    limits::Limits,
    side::{Both, Side},
    unknown::unite,
    versions::{Key, Versioned, changed, key, same_form},
};
use crate::{
    edit::{HistoryLimits, size_with_standard_fields},
    error::Result,
    memory::{add, collect, out_of_memory, push, try_collect},
    model::{Entry, EntryVersion, History, NOTHING, Time},
};

/// The version that was the current one on one side and is not any more,
/// although the history of the other side does not have it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Lost {
    pub(super) key: Key,
    pub(super) is_kept: bool,
    /// Whether the missing version in the history of the other side says
    /// anything. That side may keep no history at all.
    pub(super) is_certain: bool,
}

/// A version of a history with what tells it from others.
#[derive(Clone, Copy)]
struct Known<'e> {
    key: Key,
    /// What it takes of the size of the history.
    size: u64,
    version: &'e EntryVersion,
}

impl<'e> Known<'e> {
    fn new(version: &'e EntryVersion, key: Key) -> Self {
        let size = size_with_standard_fields(version);
        Self { key, size, version }
    }
}

/// Protects in the current version what is protected in the same version in the
/// history of the losing side.
///
/// A device whose clock is behind has the newest version in its history. That is
/// no earlier version of the merged entry, so nothing else would keep its marks.
///
/// # Errors
///
/// [`crate::Error::OutOfMemory`].
pub(super) fn join_marks_of_loser(
    current: &mut EntryVersion,
    key: Key,
    loser: &Entry,
    digester: &mut Digester,
) -> Result<()> {
    for version in loser.earlier_versions() {
        if changed(version) == key.time && version.checksum(digester)? == key.checksum {
            current.join_marks(version)?;
        }
    }
    Ok(())
}

/// Unites the histories of an entry.
///
/// `keys` are those of the current versions of both sides, `current` is the one
/// of the merged current version, which can have a later time. Returns the
/// history and the losing current version, if the other side did not know it
/// (SYNC-21a).
pub(super) fn unite_histories(
    entries: &Both<&Entry>,
    keys: &Both<Key>,
    current: Key,
    limits: &Limits,
    digester: &mut Digester,
) -> Result<(Option<History>, Option<Lost>)> {
    let winner = keys.greater();
    let loser = winner.other();
    let lists = entries.try_map(|entry| {
        let versions = entry.earlier_versions().iter();
        try_collect(versions.map(|version| Ok(Known::new(version, key(version, digester)?))))
    })?;
    let sets = lists.as_ref().try_map(|list| {
        let mut keys = collect(list.iter().map(|known| known.key))?;
        keys.sort_unstable();
        keys.dedup();
        Ok(keys)
    })?;
    let lost = *keys.get(loser);
    // Then the losing side only was not up to date.
    let is_known = !keys.is_same() && sets.get(winner).binary_search(&lost).is_ok();
    let is_other_content = lost.checksum != keys.get(winner).checksum;
    let is_conflict = is_other_content && !is_known;
    let lost_version = Known::new(&entries.get(loser).current, lost);

    let kept = if sets.is_same() && !is_conflict {
        collect(sets.local.iter().copied())?
    } else if limits.merged.is_no_history() {
        Vec::new()
    } else {
        let own = lists.get(winner).iter();
        let others = lists.get(loser).iter();
        // The current version is not an earlier one of itself.
        let others = others.filter(|known| keys.is_same() || known.key != current);
        let mut all = collect(own.chain(others).copied())?;
        let mut protected = Vec::new();
        if is_conflict {
            push(&mut all, lost_version)?;
        }
        // Also if it was known before. Without it the next merge with the same
        // side would take its version for a change that nobody has seen.
        if is_conflict || is_known {
            protected.push(lost);
        }
        let last = |list: &[Known<'_>]| list.last().map(|known| known.key);
        protected.extend(last(lists.get(winner)));
        if !is_known {
            let last = last(lists.get(loser)).filter(|key| *key != current);
            protected.extend(last);
        }
        for side in [winner, loser] {
            let is_current = keys.get(side) == keys.get(winner);
            if is_current && limits.merged.cover(*limits.sides.get(side)) {
                let list = lists.get(side);
                let within = collect(list.iter().copied())?;
                let within = newest(within, current.time, limits.merged, digester)?;
                for known in list {
                    if within.binary_search(&known.key).is_err() {
                        push(&mut protected, known.key)?;
                    }
                }
            }
        }
        let mut kept = newest(all, current.time, limits.merged, digester)?;
        kept.try_reserve(protected.len()).map_err(out_of_memory)?;
        kept.append(&mut protected);
        kept.sort_unstable();
        kept.dedup();
        kept
    };

    let mut all = collect(lists.local.iter().chain(&lists.remote).copied())?;
    // If both sides have the same current version, its form says nothing about
    // that of an earlier one with the same content. The next merge would take
    // the place and the uses from there otherwise.
    if !keys.is_same() {
        push(&mut all, lost_version)?;
    }
    all.sort_unstable_by_key(|known| known.key);
    let mut versions = Vec::new();
    for key in in_order(&kept, &lists, &sets)? {
        let start = all.partition_point(|known| known.key < key);
        let forms = all.iter().skip(start);
        let mut forms = forms.take_while(|known| known.key == key);
        if let Some(first) = forms.next() {
            // Mostly both sides have the version in the same form.
            let others = forms.filter(|known| known.version != first.version);
            let others = try_collect(others.map(|known| known.version.copy_to_keep()))?;
            let version = same_form(first.version.copy_to_keep()?, others, digester)?;
            push(&mut versions, version)?;
        }
    }
    let unknown = unite(
        &entries.map(|entry| {
            let history = entry.history.as_ref();
            history.map_or(&NOTHING, |history| &history.unknown)
        }),
        if keys.is_same() { Side::Remote } else { winner },
        digester,
    )?;
    let has_list = entries.map(|entry| entry.history.is_some());
    let is_there = has_list.local || has_list.remote || !versions.is_empty();
    let lost = is_conflict.then(|| Lost {
        key: lost,
        is_kept: kept.binary_search(&lost).is_ok(),
        is_certain: !limits.sides.get(winner).is_no_history(),
    });
    Ok((is_there.then_some(History { versions, unknown }), lost))
}

/// The keys of the newest versions that are within the limits, in the order of
/// the keys.
///
/// Of several versions with the same time, the checksum of the bare version
/// without the icon says which one goes first. The rest can change: a version
/// gets the reference to an icon that is back, or what its form lacks, only
/// while a side has the same version with it, and that must not decide which
/// one stays.
fn newest(
    mut all: Vec<Known<'_>>,
    current: Option<Time>,
    limits: HistoryLimits,
    digester: &mut Digester,
) -> Result<Vec<Key>> {
    let is_possible = |time: Time| current.is_none_or(|current| time <= current);
    let age = |known: &Known<'_>| (known.key.time.is_some_and(is_possible), known.key);
    // Two forms of the same version can have different sizes.
    all.sort_unstable_by_key(|known| (age(known), known.size));
    all.dedup_by_key(|known| known.key);
    let mut fits = limits.fitting(all.iter().map(|known| known.size))?;
    if fits.contains(&false) {
        for same in all.chunk_by_mut(|one, next| one.key.time == next.key.time) {
            if same.len() > 1 {
                let ranked = same.iter().map(|known| {
                    let checksum = known.version.bare()?.checksum_without_icon(digester)?;
                    Ok((checksum, known.key, *known))
                });
                let mut ranked = try_collect(ranked)?;
                ranked.sort_unstable_by_key(|(checksum, key, _)| (*checksum, *key));
                for (place, (.., known)) in same.iter_mut().zip(ranked) {
                    *place = known;
                }
            }
        }
        all.reverse();
        fits = limits.fitting(all.iter().map(|known| known.size))?;
    }
    let kept = all.iter().zip(fits).filter(|(_, fits)| *fits);
    let mut kept = collect(kept.map(|(known, _)| known.key))?;
    kept.sort_unstable();
    Ok(kept)
}

/// The keys in the order of the new history: from the oldest version to the
/// newest one.
///
/// If a side has exactly these versions already, its order stays as it is. A
/// history in another order is no difference that a file would have to be
/// written for.
///
/// Each key comes once. For every one of them all forms of the version are looked
/// through, so the work would grow with the square of the number if a file has the
/// same version again and again.
fn in_order(kept: &[Key], lists: &Both<Vec<Known<'_>>>, sets: &Both<Vec<Key>>) -> Result<Vec<Key>> {
    let list = |side: Side| {
        let is_same = sets.get(side).as_slice() == kept;
        let keys = lists.get(side).iter().map(|known| known.key);
        is_same.then(|| each_once(keys)).transpose()
    };
    match list(Side::Local)?.max(list(Side::Remote)?) {
        Some(order) => Ok(order),
        None => collect(kept.iter().copied()),
    }
}

/// The keys in the same order, without those that were there already.
fn each_once(keys: impl Iterator<Item = Key>) -> Result<Vec<Key>> {
    let mut seen = HashSet::new();
    let mut once = Vec::new();
    for key in keys {
        if add(&mut seen, key)? {
            push(&mut once, key)?;
        }
    }
    Ok(once)
}
