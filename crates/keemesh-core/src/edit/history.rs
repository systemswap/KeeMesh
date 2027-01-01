//! The limits for the earlier versions of an entry (KDBX-11).

use crate::{
    error::Result,
    memory::{collect, push},
    model::{Database, EntryVersion, History, Meta, Time, field_name},
    secret::SharedText,
};

// How much a version of an entry counts, in bytes. The numbers are those of
// the original, so that two programs that use the same database shorten a
// history at the same place.
const VERSION: u64 = 276;
const FIELD: u64 = 40;
const ATTACHMENT: u64 = 65;
const ASSOCIATION: u64 = 24;
const TAG: u64 = 8;
const ITEM: u64 = 16;

/// The size of a version of an entry as the limit for the history counts it,
/// see [`Meta::history_max_size`].
///
/// It is the estimate of the original (KDBX-12). A character counts two bytes,
/// one outside of the Basic Multilingual Plane four, because the original
/// keeps its texts in UTF-16. Everything that is in the version is counted,
/// also what the original would drop when it reads the file.
#[must_use]
pub fn estimated_size(version: &EntryVersion) -> u64 {
    let optional = |text: Option<&SharedText>| text.map_or(0, size_of_text);
    let fields = version.fields.iter().map(|field| {
        FIELD
            .saturating_add(size_of_text(&field.name))
            .saturating_add(size_of_text(&field.value))
    });
    let files = version.attachments.iter().map(|file| {
        let content = u64::try_from(file.content.data().len()).unwrap_or(u64::MAX);
        ATTACHMENT
            .saturating_add(size_of_text(&file.name))
            .saturating_add(content)
    });
    let auto_type = version.auto_type.iter().flat_map(|auto_type| {
        let associations = auto_type.associations.iter().map(|association| {
            ASSOCIATION
                .saturating_add(optional(association.window.as_ref()))
                .saturating_add(optional(association.sequence.as_ref()))
        });
        associations.chain([optional(auto_type.default_sequence.as_ref())])
    });
    // Without memory for the list the tags count nothing. The estimate decides
    // what leaves a history, so it must rather be too small than too large.
    let tags = version.tags().unwrap_or_default();
    let tags = tags.iter().map(|tag| TAG.saturating_add(size_of(tag)));
    let data = version.custom_data.iter().flat_map(|data| &data.items);
    let data = data.map(|item| {
        ITEM.saturating_add(optional(item.key.as_ref()))
            .saturating_add(optional(item.value.as_ref()))
    });
    let parts = fields.chain(files).chain(auto_type).chain(tags).chain(data);
    parts.fold(
        VERSION.saturating_add(optional(version.override_url.as_ref())),
        u64::saturating_add,
    )
}

/// The size of a version that has all standard fields.
///
/// A program can leave out empty ones or write them. Two forms of the same
/// version have to count the same in a merge, and the original counts what it
/// has written itself.
pub(crate) fn size_with_standard_fields(version: &EntryVersion) -> u64 {
    let missing = field_name::STANDARD.into_iter();
    let missing = missing.filter(|name| version.field(name).is_none());
    missing.fold(estimated_size(version), |size, name| {
        size.saturating_add(FIELD).saturating_add(size_of(name))
    })
}

fn size_of_text(text: &SharedText) -> u64 {
    size_of(text.expose())
}

/// Two bytes for each unit of UTF-16.
fn size_of(text: &str) -> u64 {
    let units = if text.is_ascii() {
        text.len()
    } else {
        text.encode_utf16().count()
    };
    u64::try_from(units).unwrap_or(u64::MAX).saturating_mul(2)
}

/// How many earlier versions an entry keeps and how large they may be
/// together. `None` means any number and any size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HistoryLimits {
    items: Option<u64>,
    size: Option<u64>,
}

impl HistoryLimits {
    pub(crate) fn new(items: Option<u64>, size: Option<u64>) -> Self {
        Self { items, size }
    }

    /// The limits of a database. Absent ones have the default of the
    /// original; negative and unreadable ones mean that there is none.
    pub(crate) fn of(meta: &Meta) -> Self {
        Self::new(meta.history_max_items(), meta.history_max_size())
    }

    /// Whether each of the limits leaves at least as much room as that of the
    /// others.
    pub(crate) fn cover(self, others: Self) -> bool {
        let covers = |own: Option<u64>, other: Option<u64>| {
            own.is_none_or(|own| other.is_some_and(|other| other <= own))
        };
        covers(self.items, others.items) && covers(self.size, others.size)
    }

    /// Shortens a history to whose end a change has just added the version that
    /// it replaces. See [`HistoryLimits::shorten`].
    ///
    /// That version is the last to go, whatever the times say. They cannot be
    /// trusted for it: another device whose clock ran ahead can have written
    /// versions with times that this change does not reach for days. The one
    /// just added would count as the oldest then and be gone at once, and with
    /// it a password that is nowhere else.
    pub(super) fn apply_to_change(self, history: &mut History) -> usize {
        self.shorten(history, |versions| {
            let Some((added, others)) = versions.split_last() else {
                return Ok(Vec::new());
            };
            let mut order = oldest_first(others, last_modified(added))?;
            push(&mut order, others.len())?;
            Ok(order)
        })
    }

    /// Shortens the history of an entry whose current version was last
    /// modified at `newest`. See [`HistoryLimits::shorten`].
    pub(super) fn apply(self, history: &mut History, newest: Option<Time>) -> usize {
        self.shorten(history, |versions| oldest_first(versions, newest))
    }

    /// Removes versions until the rest is within the limits, the oldest one
    /// first: by number and then by size. Returns how many were removed. What
    /// else is in the history stays.
    ///
    /// The newest version stays whatever its size, unless one of the limits is
    /// zero, which means that the user wants no history. Otherwise a change of
    /// an entry with a large attachment would remove the version that it has
    /// just added, and the old password would be gone at once without a word.
    ///
    /// If there is no memory to find out which ones are too many, all of them
    /// stay. The next change of the entry removes them.
    fn shorten(
        self,
        history: &mut History,
        oldest_first: impl FnOnce(&[EntryVersion]) -> Result<Vec<usize>>,
    ) -> usize {
        let versions = &mut history.versions;
        let Ok(is_kept) = self.choose(versions, oldest_first) else {
            return 0;
        };
        let before = versions.len();
        let mut is_kept = is_kept.into_iter();
        versions.retain(|_| is_kept.next().unwrap_or(true));
        before.saturating_sub(versions.len())
    }

    /// Whether each of the versions stays. The list can end early: the rest
    /// stays.
    fn choose(
        self,
        versions: &[EntryVersion],
        oldest_first: impl FnOnce(&[EntryVersion]) -> Result<Vec<usize>>,
    ) -> Result<Vec<bool>> {
        let mut count = u64::try_from(versions.len()).unwrap_or(u64::MAX);
        let is_beyond = |value: u64, limit: Option<u64>| limit.is_some_and(|limit| value > limit);
        let sizes: Vec<u64> = match self.size {
            Some(_) => collect(versions.iter().map(estimated_size))?,
            None => Vec::new(),
        };
        let mut size = sizes.iter().copied().fold(0, u64::saturating_add);
        if !is_beyond(count, self.items) && !is_beyond(size, self.size) {
            return Ok(Vec::new());
        }

        let mut is_kept = collect(versions.iter().map(|_| true))?;
        for index in oldest_first(versions)? {
            // As long as there are too many versions, their size does not
            // matter: both limits remove the same one next.
            let is_too_large = is_beyond(size, self.size) && (count > 1 || self.size == Some(0));
            if !is_beyond(count, self.items) && !is_too_large {
                break;
            }
            if let Some(is_kept) = is_kept.get_mut(index) {
                *is_kept = false;
            }
            count = count.saturating_sub(1);
            size = size.saturating_sub(sizes.get(index).copied().unwrap_or(0));
        }
        Ok(is_kept)
    }

    /// Whether the user wants no history: one of the limits is zero.
    pub(crate) fn is_no_history(self) -> bool {
        self.items == Some(0) || self.size == Some(0)
    }

    /// Which versions stay if several histories become one. `sizes` are those of
    /// the versions, in the order in which they are to stay.
    ///
    /// Every version stays that still fits behind those in front of it, and the
    /// first one always, as in [`HistoryLimits::shorten`]. Another one that is
    /// too large is passed over and does not end the list. What stays is
    /// therefore the same whichever of the others are there: devices that merge
    /// the same versions in another order, or some of them twice, keep the same
    /// ones (SYNC-23).
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub(crate) fn fitting(self, sizes: impl IntoIterator<Item = u64>) -> Result<Vec<bool>> {
        let (mut count, mut total) = (0u64, 0u64);
        let is_within = |value: u64, limit: Option<u64>| limit.is_none_or(|limit| value <= limit);
        let sizes = sizes.into_iter();
        let fits = sizes.map(|size| {
            let (next, sum) = (count.saturating_add(1), total.saturating_add(size));
            let fits = count == 0 || (is_within(next, self.items) && is_within(sum, self.size));
            if fits {
                (count, total) = (next, sum);
            }
            fits && !self.is_no_history()
        });
        collect(fits)
    }

    /// How many of the newest versions another program leaves that removes the
    /// oldest ones until the rest is within the limits, also the last one if that
    /// is too large. `sizes` are those of the versions, the newest one first.
    pub(crate) fn newest(self, sizes: impl IntoIterator<Item = u64>) -> usize {
        let is_within = |value: u64, limit: Option<u64>| limit.is_none_or(|limit| value <= limit);
        let (mut count, mut total) = (0u64, 0u64);
        let kept = sizes.into_iter().take_while(|size| {
            count = count.saturating_add(1);
            total = total.saturating_add(*size);
            is_within(count, self.items) && is_within(total, self.size)
        });
        kept.count()
    }

    /// Applies the limits to every entry of a database. Returns how many
    /// versions were removed.
    pub(super) fn apply_to_all(self, database: &mut Database) -> usize {
        let mut removed = 0usize;
        database.change_groups(|group| {
            for entry in &mut group.entries {
                let newest = last_modified(&entry.current);
                if let Some(history) = &mut entry.history {
                    removed = removed.saturating_add(self.apply(history, newest));
                }
            }
        });
        removed
    }
}

pub(super) fn last_modified(version: &EntryVersion) -> Option<Time> {
    let times = version.times.as_ref();
    times.and_then(|times| times.last_modified.get())
}

/// The numbers of the versions, the oldest one first.
///
/// The time of the last modification says how old a version is. Of two with
/// the same time the one that stands in front counts as older, because new
/// versions are added at the end. A version without a time counts as old as
/// the one in front of it, and as the oldest if there is none.
///
/// `newest` is the time of the version that has replaced them all. A later one
/// comes from a clock that ran ahead, so it says nothing and counts as none.
fn oldest_first(versions: &[EntryVersion], newest: Option<Time>) -> Result<Vec<usize>> {
    let is_possible = |time: &Time| newest.is_none_or(|newest| *time <= newest);
    let mut before: Option<Time> = None;
    let mut ages: Vec<(Option<Time>, usize)> = Vec::new();
    for (index, version) in versions.iter().enumerate() {
        before = last_modified(version).filter(is_possible).or(before);
        push(&mut ages, (before, index))?;
    }
    ages.sort_unstable();
    collect(ages.into_iter().map(|(_, index)| index))
}
