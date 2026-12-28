//! Changes to a database, as a user makes them.
//!
//! The model lets a caller change every value. The functions here do what else
//! belongs to a change: they keep the version before in the history, set the
//! times, record deletions and refuse what a file could not hold. The next
//! merge with another device relies on that (KDBX-10, SYNC-15 to SYNC-20). The
//! benchmark is the behaviour of the original (KDBX-12).
//!
//! # Rules for all functions
//!
//! * The caller hands in the current time. If its clock is behind a time that
//!   is already in the database, a change gets that time plus one second, so
//!   that it never looks older than what it replaces.
//! * An error means that nothing was changed.
//! * If there is nothing to change, nothing changes: no time, no history.
//!   Values are compared by what a program makes of them, so an absent value
//!   and its default are the same.
//! * What a function does not deal with stays as it is, also what this program
//!   does not know (KDBX-05).
//! * Objects are named by their identifier. If a file has two groups or
//!   entries with the same one, they can be read, but not changed or deleted
//!   until one of them has another identifier.
//!
//! # Entries
//!
//! An editor works on a [`copy`](crate::model::EntryVersion::copy) of
//! [`Entry::current`](crate::model::Entry) or on a [`new_entry`] and hands the
//! finished version to [`change_entry`] or [`add_entry`]. Until then nothing
//! reaches the database (UI-12).
//!
//! # Deleting
//!
//! [`delete`] moves an object to the recycle bin and never destroys anything.
//! If that is not possible, it says so, and the user can decide for
//! [`delete_permanently`]. [`move_to`] brings an object back.

mod clock;
mod content;
mod create;
mod deleting;
mod entered;
mod entries;
mod groups;
mod history;
mod icons;
mod moving;
mod place;
mod records;
mod restoring;
mod settings;

pub(crate) use clock::second_after;
pub use content::{EntryPart, differences, is_same_content, members};
pub use create::new_database;
pub use deleting::{
    Deletion, PermanentReason, delete, delete_permanently, empty_recycle_bin, recycle_bin,
};
pub use entries::{add_entry, change_entry, new_entry, remove_versions, restore_version};
pub use groups::{GroupProperties, add_group, change_group};
pub use history::estimated_size;
pub(crate) use history::{HistoryLimits, size_with_standard_fields};
pub(crate) use icons::newest_icon_uses;
pub use icons::{
    IconUses, MAX_ICON_NAME, add_icon, delete_icons, icon_uses, remove_unused_icons, rename_icon,
    replace_icon_image,
};
pub use moving::move_to;
pub(crate) use place::check_elements_of;
pub use restoring::restore_part;
pub use settings::{
    MasterKeyPolicy, ProtectedFields, note_master_key_change, note_settings_change, set_colour,
    set_default_user_name, set_description, set_entry_templates_group, set_history_limits,
    set_master_key_policy, set_memory_protection, set_name, set_recycle_bin,
    set_recycle_bin_enabled,
};
