//! Which icon a group or an entry has.

use keemesh_core::model::{Database, EntryVersion, Group, Uuid};

/// The icon as the file names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct IconRef {
    /// The number of the built-in icon.
    pub(crate) number: u32,
    /// A picture in the database that is shown instead.
    pub(crate) custom: Option<Uuid>,
}

impl IconRef {
    pub(crate) fn of_version(version: &EntryVersion) -> Self {
        Self {
            number: version.icon(),
            custom: version.custom_icon(),
        }
    }

    pub(crate) fn of_group(group: &Group) -> Self {
        Self {
            number: group.icon(),
            custom: group.custom_icon(),
        }
    }
}

/// The identifiers of the pictures in the database, in the order of the file.
pub(crate) fn own_icons(database: &Database) -> Vec<Uuid> {
    let icons = database.meta.custom_icons.iter();
    icons
        .flat_map(|icons| &icons.icons)
        .filter_map(|icon| icon.uuid)
        .collect()
}
