//! The settings that are part of the database.
//!
//! Each setting has a time at which it was changed, of its own or together
//! with others. A merge takes the setting with the later time (SYNC-20), so
//! the time is set exactly when the setting really changes: if a program
//! would make something else of the new value than of the one before. The new
//! time is the current one, or a second after the one before if the clock is
//! behind that.

use super::{
    clock::after,
    entered::check_text,
    history::HistoryLimits,
    place::{find_group, problem},
};
use crate::{
    error::{EditProblem, Result},
    model::{Colour, Database, MemoryProtection, Meta, Time, Uuid, Value, field_name},
    secret::SharedText,
};

/// The number that stands for "no limit" and "never".
const NONE: i64 = -1;

/// The largest limit for the number of versions that the format has room for.
const LARGEST_ITEMS: u64 = i32::MAX.unsigned_abs() as u64;

/// The largest of all other limits that the format has room for.
const LARGEST: u64 = i64::MAX.unsigned_abs();

/// Which of the standard fields the database wants to be protected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProtectedFields {
    /// The title.
    pub title: bool,
    /// The user name.
    pub user_name: bool,
    /// The password.
    pub password: bool,
    /// The address.
    pub url: bool,
    /// The notes.
    pub notes: bool,
}

impl ProtectedFields {
    /// What the settings of a database say.
    #[must_use]
    pub fn of(meta: &Meta) -> Self {
        Self {
            title: meta.protects(field_name::TITLE),
            user_name: meta.protects(field_name::USER_NAME),
            password: meta.protects(field_name::PASSWORD),
            url: meta.protects(field_name::URL),
            notes: meta.protects(field_name::NOTES),
        }
    }
}

/// When the user should or must choose another master key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MasterKeyPolicy {
    /// Days after which another one is recommended. `None` means never.
    pub recommended_after: Option<u64>,
    /// Days after which another one is demanded. `None` means never.
    pub forced_after: Option<u64>,
    /// Whether another one is demanded once, when the database is opened the
    /// next time.
    pub forced_once: bool,
}

impl MasterKeyPolicy {
    /// What the settings of a database say.
    #[must_use]
    pub fn of(meta: &Meta) -> Self {
        Self {
            recommended_after: meta.master_key_change_recommended_after(),
            forced_after: meta.master_key_change_forced_after(),
            forced_once: meta.is_master_key_change_forced_once(),
        }
    }
}

/// Sets a text and its time, if it is another one.
fn set_text(
    text: &mut Option<SharedText>,
    changed: &mut Value<Time>,
    new: &str,
    now: Time,
) -> Result<bool> {
    if text.as_ref().map_or("", SharedText::expose) == new {
        return Ok(false);
    }
    check_text(new)?;
    *text = Some(SharedText::copy_of(new)?);
    *changed = after(now, changed).into();
    Ok(true)
}

/// Gives the database another name. Returns whether it had another one.
///
/// # Errors
///
/// [`EditProblem::Characters`] if the name has characters that the format
/// cannot hold, and [`crate::Error::OutOfMemory`].
pub fn set_name(database: &mut Database, name: &str, now: Time) -> Result<bool> {
    let meta = &mut database.meta;
    set_text(&mut meta.name, &mut meta.name_changed, name, now)
}

/// Gives the database another description. Returns whether it had another one.
///
/// # Errors
///
/// As [`set_name`].
pub fn set_description(database: &mut Database, description: &str, now: Time) -> Result<bool> {
    let meta = &mut database.meta;
    let changed = &mut meta.description_changed;
    set_text(&mut meta.description, changed, description, now)
}

/// Sets the user name for new entries. Returns whether it was another one.
///
/// # Errors
///
/// As [`set_name`].
pub fn set_default_user_name(database: &mut Database, name: &str, now: Time) -> Result<bool> {
    let meta = &mut database.meta;
    let changed = &mut meta.default_user_name_changed;
    set_text(&mut meta.default_user_name, changed, name, now)
}

/// Sets the colour of the database, or none. Returns whether it was another
/// one.
pub fn set_colour(database: &mut Database, colour: Option<[u8; 3]>, now: Time) -> bool {
    let meta = &mut database.meta;
    let text = meta.colour.as_ref().map_or("", |own| own.text().expose());
    let is_same = match colour {
        Some(_) => meta.colour.as_ref().and_then(Colour::rgb) == colour,
        None => text.is_empty(),
    };
    if !is_same {
        meta.colour = Some(colour.map_or_else(Colour::default, Colour::from_rgb));
        note_settings_change(database, now);
    }
    !is_same
}

/// Switches the recycle bin on or off. Returns whether that is a change.
///
/// The group and everything in it stay when the recycle bin is switched off.
pub fn set_recycle_bin_enabled(database: &mut Database, is_enabled: bool, now: Time) -> bool {
    let meta = &mut database.meta;
    if meta.is_recycle_bin_enabled() == is_enabled {
        return false;
    }
    meta.recycle_bin_enabled = is_enabled.into();
    meta.recycle_bin_changed = after(now, &meta.recycle_bin_changed).into();
    true
}

/// Makes a group the recycle bin, or none, so that a new one is created when
/// it is needed. Returns whether that is a change.
///
/// # Errors
///
/// * [`EditProblem::UnknownObject`] and [`EditProblem::RepeatedIdentifier`],
/// * [`EditProblem::TopmostGroup`] for the topmost group, which cannot be the
///   recycle bin.
pub fn set_recycle_bin(database: &mut Database, group: Option<Uuid>, now: Time) -> Result<bool> {
    if let Some(group) = group
        && find_group(database, group)?.is_empty()
    {
        return Err(problem(EditProblem::TopmostGroup));
    }
    let meta = &mut database.meta;
    if meta.recycle_bin() == group {
        return Ok(false);
    }
    meta.recycle_bin = group.unwrap_or(Uuid::ZERO).into();
    meta.recycle_bin_changed = after(now, &meta.recycle_bin_changed).into();
    Ok(true)
}

/// Chooses the group with the templates for new entries, or none. Returns
/// whether that is a change.
///
/// # Errors
///
/// [`EditProblem::UnknownObject`] and [`EditProblem::RepeatedIdentifier`].
pub fn set_entry_templates_group(
    database: &mut Database,
    group: Option<Uuid>,
    now: Time,
) -> Result<bool> {
    if let Some(group) = group {
        find_group(database, group)?;
    }
    let meta = &mut database.meta;
    if meta.entry_templates_group() == group {
        return Ok(false);
    }
    meta.entry_templates_group = group.unwrap_or(Uuid::ZERO).into();
    let changed = &mut meta.entry_templates_group_changed;
    *changed = after(now, changed).into();
    Ok(true)
}

/// Sets how many earlier versions an entry keeps and how large they may be
/// together, by the estimate of [`super::estimated_size`]. `None` means any
/// number and any size; larger numbers than the format has room for mean its
/// largest one.
///
/// If this is a change, the histories of all entries are shortened at once
/// (KDBX-11): first by number and then by size, the oldest version first. The
/// newest earlier version of an entry goes only if one of the limits is zero,
/// which means that there is to be no history. The entries do not count as
/// changed. If there is no memory to find the oldest versions of an entry, it
/// keeps all of them until its next change. Returns how many versions are gone
/// for good.
pub fn set_history_limits(
    database: &mut Database,
    max_items: Option<u64>,
    max_size: Option<u64>,
    now: Time,
) -> usize {
    let meta = &mut database.meta;
    let max_items = max_items.map(|items| items.min(LARGEST_ITEMS));
    let max_size = max_size.map(|size| size.min(LARGEST));
    let is_new_number = meta.history_max_items() != max_items;
    let is_new_size = meta.history_max_size() != max_size;
    if is_new_number {
        let number = i32::try_from(to_number(max_items));
        meta.history_max_items = number.unwrap_or(i32::MAX).into();
    }
    if is_new_size {
        meta.history_max_size = to_number(max_size).into();
    }
    if !is_new_number && !is_new_size {
        return 0;
    }
    note_settings_change(database, now);
    HistoryLimits::of(&database.meta).apply_to_all(database)
}

/// Chooses which standard fields are protected. Returns whether that is a
/// change.
///
/// A field that is marked as protected itself stays protected, whatever is
/// chosen here, see [`Database::is_protected`].
pub fn set_memory_protection(database: &mut Database, fields: ProtectedFields, now: Time) -> bool {
    let before = ProtectedFields::of(&database.meta);
    if before == fields {
        return false;
    }
    let settings = &mut database.meta.memory_protection;
    let settings: &mut MemoryProtection = settings.get_or_insert_default();
    for (setting, before, wanted) in [
        (&mut settings.title, before.title, fields.title),
        (&mut settings.user_name, before.user_name, fields.user_name),
        (&mut settings.password, before.password, fields.password),
        (&mut settings.url, before.url, fields.url),
        (&mut settings.notes, before.notes, fields.notes),
    ] {
        if before != wanted {
            *setting = wanted.into();
        }
    }
    note_settings_change(database, now);
    true
}

/// Chooses when another master key is recommended or demanded. Returns
/// whether that is a change.
pub fn set_master_key_policy(database: &mut Database, policy: MasterKeyPolicy, now: Time) -> bool {
    let before = MasterKeyPolicy::of(&database.meta);
    let days = |days: Option<u64>| days.map(|days| days.min(LARGEST));
    let policy = MasterKeyPolicy {
        recommended_after: days(policy.recommended_after),
        forced_after: days(policy.forced_after),
        ..policy
    };
    if before == policy {
        return false;
    }
    let meta = &mut database.meta;
    if before.recommended_after != policy.recommended_after {
        meta.master_key_change_recommended = to_number(policy.recommended_after).into();
    }
    if before.forced_after != policy.forced_after {
        meta.master_key_change_forced = to_number(policy.forced_after).into();
    }
    if before.forced_once != policy.forced_once {
        meta.master_key_change_forced_once = policy.forced_once.into();
    }
    note_settings_change(database, now);
    true
}

/// Notes that the database has another master key now (PW-03). Two devices
/// find out by this time which key is the newer one (PW-11).
///
/// A change that was demanded once is done with it. The original handles that
/// in the same way. If the demand stayed, every program would ask for another
/// key after every opening.
pub fn note_master_key_change(database: &mut Database, now: Time) {
    let meta = &mut database.meta;
    meta.master_key_changed = after(now, &meta.master_key_changed).into();
    if meta.is_master_key_change_forced_once() {
        meta.master_key_change_forced_once = false.into();
    }
}

/// Notes that a setting without a time of its own was changed. To be called
/// for the settings of the file, which are not part of the database: cipher,
/// key derivation and compression (SYNC-20a).
pub fn note_settings_change(database: &mut Database, now: Time) {
    let changed = &mut database.meta.settings_changed;
    *changed = after(now, changed).into();
}

/// The number that stands for a limit in the file.
fn to_number(limit: Option<u64>) -> i64 {
    limit.map_or(NONE, |limit| i64::try_from(limit).unwrap_or(i64::MAX))
}
