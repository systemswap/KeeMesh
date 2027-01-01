//! The limits for the histories (SYNC-20, KDBX-11).
//!
//! They belong to the settings without a time of their own, but a merge never
//! lowers a limit of the local side. A program can take over the time of these
//! settings without the limits, or give them a new time although nobody has changed
//! a limit. What comes from there looks newer than it is, and a small limit costs
//! versions that may hold a password. So the larger one counts, each limit for
//! itself.
//!
//! Only if the settings of the local side are newer, its own limits count, also if
//! they are smaller: that is where a user lowers them. Another device that gets
//! these settings keeps its larger ones.
//!
//! That the target has other limits is no reason to write it.

use super::{
    Conflict, Setting, Subject,
    meta::give_attributes,
    side::{Both, Side},
};
use crate::{
    edit::HistoryLimits,
    error::Result,
    memory::push,
    model::{Meta, Time},
};

const ITEMS: &str = "HistoryMaxItems";
const SIZE: &str = "HistoryMaxSize";

/// The limits of both sides and those of the merged database.
#[derive(Debug, Clone, Copy)]
pub(super) struct Limits {
    pub(super) merged: HistoryLimits,
    pub(super) sides: Both<HistoryLimits>,
    items: Choice,
    size: Choice,
}

/// Which side a limit comes from.
#[derive(Debug, Clone, Copy)]
struct Choice {
    side: Side,
    /// Both sides have the same one, however it is written.
    is_same: bool,
    /// The other one is not only replaced by newer settings, so the log names it.
    is_discarded: bool,
}

impl Choice {
    /// `limits` are `None` if there is none, `forms` tell how they are written.
    fn of<T: Ord>(
        limits: Both<Option<u64>>,
        forms: Both<T>,
        changed: &Both<Option<Time>>,
        newer: Side,
    ) -> Self {
        // No limit has more room than any other one.
        let room = limits.map(|limit| (limit.is_none(), limit));
        let is_same = limits.is_same();
        let side = match newer {
            _ if is_same => forms.greater(),
            Side::Local => Side::Local,
            Side::Remote => room.later(),
        };
        Self {
            side,
            is_same,
            is_discarded: !is_same && (changed.is_same() || side != newer),
        }
    }
}

impl Limits {
    /// `newer` is the side with the newer settings, and the remote one if both are
    /// equally new.
    pub(super) fn of(meta: &Both<&Meta>, newer: Side) -> Self {
        let changed = meta.map(|meta| meta.settings_changed.get());
        let items = meta.map(Meta::history_max_items);
        let size = meta.map(Meta::history_max_size);
        let forms = meta.map(|meta| &meta.history_max_items);
        let of_items = Choice::of(items, forms, &changed, newer);
        let forms = meta.map(|meta| &meta.history_max_size);
        let of_size = Choice::of(size, forms, &changed, newer);
        Self {
            merged: HistoryLimits::new(*items.get(of_items.side), *size.get(of_size.side)),
            sides: meta.map(HistoryLimits::of),
            items: of_items,
            size: of_size,
        }
    }

    /// Writes the limits into the merged settings. The log names those that were
    /// not taken, as it does with other settings.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub(super) fn give(
        &self,
        meta: &Both<&Meta>,
        united: &mut Meta,
        conflicts: &mut Vec<Conflict>,
    ) -> Result<()> {
        let items = &meta.get(self.items.side).history_max_items;
        united.history_max_items.clone_from(items);
        let size = &meta.get(self.size.side).history_max_size;
        united.history_max_size.clone_from(size);
        for (name, choice) in [(ITEMS, self.items), (SIZE, self.size)] {
            // The attributes of the same value are united already.
            if !choice.is_same {
                let from = &meta.get(choice.side).unknown;
                give_attributes(&[name], from, &mut united.unknown)?;
            }
            let conflict = Conflict {
                subject: Subject::Setting(Setting::General),
                discarded: choice.side.other(),
            };
            if choice.is_discarded && !conflicts.contains(&conflict) {
                push(conflicts, conflict)?;
            }
        }
        Ok(())
    }
}
