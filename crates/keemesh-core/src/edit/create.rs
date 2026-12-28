//! A new database.

use super::{
    entered::check_text,
    groups::{GroupProperties, new_group},
};
use crate::{
    error::Result,
    model::{Colour, CustomData, Database, DeletedObjects, MemoryProtection, Meta, Time, Uuid},
    secret::SharedText,
};

/// A new database with an empty topmost group (KDBX-06).
///
/// The settings are those of a new database of the original, and all of them
/// are there: the recycle bin is switched on, an entry keeps ten earlier
/// versions and at most 6 MiB of them, and only the passwords are protected.
/// The group for the recycle bin is created when something is deleted for the
/// first time, see [`super::delete`].
///
/// [`crate::kdbx::Settings::for_new_database`] gives the settings of the file,
/// and [`crate::file::save`] makes a file of both.
///
/// # Errors
///
/// * [`crate::error::EditProblem::Characters`] if one of the names has
///   characters that the format cannot hold,
/// * [`crate::Error::NoRandomNumbers`] and [`crate::Error::OutOfMemory`].
pub fn new_database(name: &str, topmost_group: &str, now: Time) -> Result<Database> {
    check_text(name)?;
    check_text(topmost_group)?;
    let properties = GroupProperties {
        name: SharedText::copy_of(topmost_group)?,
        ..GroupProperties::default()
    };
    let mut database = Database::new(new_group(&properties, now)?);
    database.meta = Meta {
        settings_changed: now.into(),
        name: Some(SharedText::copy_of(name)?),
        name_changed: now.into(),
        description: Some(SharedText::new()),
        description_changed: now.into(),
        default_user_name: Some(SharedText::new()),
        default_user_name_changed: now.into(),
        maintenance_history_days: 365.into(),
        colour: Some(Colour::default()),
        master_key_changed: now.into(),
        master_key_change_recommended: (-1).into(),
        master_key_change_forced: (-1).into(),
        memory_protection: Some(MemoryProtection {
            title: false.into(),
            user_name: false.into(),
            password: true.into(),
            url: false.into(),
            notes: false.into(),
            ..MemoryProtection::default()
        }),
        recycle_bin_enabled: true.into(),
        recycle_bin: Uuid::ZERO.into(),
        recycle_bin_changed: now.into(),
        entry_templates_group: Uuid::ZERO.into(),
        entry_templates_group_changed: now.into(),
        history_max_items: 10.into(),
        history_max_size: (6 << 20).into(),
        last_selected_group: Uuid::ZERO.into(),
        last_top_visible_group: Uuid::ZERO.into(),
        custom_data: Some(CustomData::default()),
        ..Meta::default()
    };
    database.deleted_objects = Some(DeletedObjects::default());
    Ok(database)
}
