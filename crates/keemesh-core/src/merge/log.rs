//! What a merge did, as data for the summary that the user sees (SYNC-21).
//!
//! Objects are named by their identifiers. Titles and other texts are in the
//! databases, where they stay secret.

use super::{checksum::Checksum, side::Side};
use crate::{
    model::{Time, Uuid},
    secret::SharedText,
};

/// What a merge changes on one side.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    /// The groups and entries that change. One that is both changed and moved
    /// is in the list twice. Icons are not in it, they count as `others`.
    pub objects: Vec<ObjectChange>,
    /// Whether anything else changes: earlier versions, icons, settings or the
    /// list of deleted objects.
    pub others: bool,
}

impl Changes {
    /// Whether the side has everything already that is in the merged database.
    /// The state of the view and the times and numbers of uses do not count:
    /// otherwise every look at an entry would be a reason to write the file.
    /// Neither does the order of the objects in a group.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.objects.is_empty() && !self.others
    }

    /// How many groups or entries change in this way.
    #[must_use]
    pub fn count(&self, kind: ObjectKind, change: Change) -> usize {
        let objects = self.objects.iter();
        objects
            .filter(|object| object.kind == kind && object.change == change)
            .count()
    }
}

/// A group or an entry that a merge changes on one side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectChange {
    /// The identifier.
    pub uuid: Uuid,
    /// What it belongs to.
    pub kind: ObjectKind,
    /// What happens to the object.
    pub change: Change,
}

/// The kinds of objects with an identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ObjectKind {
    /// A group.
    Group,
    /// An entry.
    Entry,
    /// A custom icon.
    Icon,
}

/// How a merge changes an object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Change {
    /// The side did not have it.
    New,
    /// It gets another content, or a newer time of the last change.
    Changed,
    /// It gets into another group.
    Moved,
    /// It is not there any more. The old version of the side still has it.
    Deleted,
}

/// What a merge had to decide.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Log {
    /// The entries that were changed on both sides (SYNC-21a).
    pub changed_on_both_sides: Vec<ChangedOnBothSides>,
    /// The entries that may have been changed on both sides. The side with the
    /// newer version keeps no history, so it cannot be told whether it knew the
    /// other version. Usually it did.
    pub possibly_changed_on_both_sides: Vec<ChangedOnBothSides>,
    /// The moves of groups that could not be made (SYNC-17b).
    pub discarded_moves: Vec<DiscardedMove>,
    /// Values without a history that were changed on both sides in the same
    /// second.
    pub conflicts: Vec<Conflict>,
}

/// An entry that was changed on both sides.
///
/// The version of one side is the current one now, the version of the other
/// side is in the history. The user should look at it: it can hold a new
/// password.
///
/// An entry is named exactly if the history of the side with the newer version
/// did not have the losing one. A side that only was not up to date is not
/// named. There is one exception: if an entry was changed more often on the one
/// side than its history has room for, the version of the other side is not in
/// it any more and looks like a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChangedOnBothSides {
    /// The identifier of the entry.
    pub entry: Uuid,
    /// The time of the last change of the losing version, or `None` if it has
    /// none that can be read.
    pub modified: Option<Time>,
    /// The checksum of the losing version, see [`super::checksum`]. A history
    /// can have several versions with the same time.
    pub checksum: Checksum,
    /// Whether the version is in the history of the merged entry. It is not if
    /// a limit of the database says that there is to be no history. Then only
    /// the old state of the side still has it.
    pub is_kept: bool,
}

/// A move of a group that was left out, because it and newer moves exclude each
/// other or make the tree too deep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiscardedMove {
    /// The identifier of the group.
    pub group: Uuid,
    /// The side on which the group was moved.
    pub side: Side,
}

/// A value that both sides have changed in the same second, or that differs
/// and has no time.
///
/// There is no history for it. The value of one side is gone after the merge,
/// so the user has to be told while the old state of this side still exists. That
/// is the local side, unless its recycle bin or its group with templates is the only
/// one of the two that is still there.
///
/// A smaller limit for the histories that the other side has is named as well if it
/// was not taken, also if the settings there are newer (KDBX-11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    /// What the value belongs to.
    pub subject: Subject,
    /// The side whose value was not taken.
    pub discarded: Side,
}

/// What can be in conflict.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Subject {
    /// The properties of the group with this identifier.
    Group(Uuid),
    /// The custom icon with this identifier.
    Icon(Uuid),
    /// Settings of the database.
    Setting(Setting),
    /// The item with this name in the custom data of the database.
    CustomData(SharedText),
}

/// The settings of the database that are taken together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Setting {
    /// The name of the database.
    Name,
    /// The description.
    Description,
    /// The user name for new entries.
    DefaultUserName,
    /// The recycle bin.
    RecycleBin,
    /// The group with the templates for new entries.
    EntryTemplates,
    /// All settings without a time of their own: the colour, the limits for the
    /// history, the protected fields and the rules for the master key.
    General,
}
