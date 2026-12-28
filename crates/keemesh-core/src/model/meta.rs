//! The settings and lists that belong to the database as a whole.

use std::sync::Arc;

use super::{Colour, CustomData, Time, Unknown, Uuid, Value, field_name};
use crate::{
    error::Result,
    secret::{SecretBytes, SharedText},
};

/// Everything a database says about itself.
///
/// Text and lists are `None` if the file does not contain them.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Meta {
    /// The program that has written the file. A save puts the name of this
    /// program here.
    pub generator: Option<SharedText>,
    /// When one of these settings was changed.
    pub settings_changed: Value<Time>,
    /// The name of the database.
    pub name: Option<SharedText>,
    /// When the name was changed.
    pub name_changed: Value<Time>,
    /// The description of the database.
    pub description: Option<SharedText>,
    /// When the description was changed.
    pub description_changed: Value<Time>,
    /// The user name for new entries.
    pub default_user_name: Option<SharedText>,
    /// When the user name for new entries was changed.
    pub default_user_name_changed: Value<Time>,
    /// See [`Meta::maintenance_history_days`].
    pub maintenance_history_days: Value<u32>,
    /// The colour of the database.
    pub colour: Option<Colour>,
    /// When the master key was changed.
    pub master_key_changed: Value<Time>,
    /// See [`Meta::master_key_change_recommended_after`].
    pub master_key_change_recommended: Value<i64>,
    /// See [`Meta::master_key_change_forced_after`].
    pub master_key_change_forced: Value<i64>,
    /// See [`Meta::is_master_key_change_forced_once`].
    pub master_key_change_forced_once: Value<bool>,
    /// Which standard fields are protected, see [`Meta::protects`].
    pub memory_protection: Option<MemoryProtection>,
    /// Icons that are part of the database.
    pub custom_icons: Option<CustomIcons>,
    /// See [`Meta::is_recycle_bin_enabled`].
    pub recycle_bin_enabled: Value<bool>,
    /// See [`Meta::recycle_bin`].
    pub recycle_bin: Value<Uuid>,
    /// When the recycle bin was switched on or off or changed its group.
    pub recycle_bin_changed: Value<Time>,
    /// See [`Meta::entry_templates_group`].
    pub entry_templates_group: Value<Uuid>,
    /// When the group with the templates was changed.
    pub entry_templates_group_changed: Value<Time>,
    /// See [`Meta::history_max_items`].
    pub history_max_items: Value<i32>,
    /// See [`Meta::history_max_size`].
    pub history_max_size: Value<i64>,
    /// The group that was selected last.
    pub last_selected_group: Value<Uuid>,
    /// The group that was at the top of the visible part of the tree.
    pub last_top_visible_group: Value<Uuid>,
    /// Data of plugins and other programs.
    pub custom_data: Option<CustomData>,
    /// What else the file contains here.
    pub unknown: Unknown,
}

/// Which of the standard fields are protected.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct MemoryProtection {
    /// The title. The default is no.
    pub title: Value<bool>,
    /// The user name. The default is no.
    pub user_name: Value<bool>,
    /// The password. The default is yes.
    pub password: Value<bool>,
    /// The address. The default is no.
    pub url: Value<bool>,
    /// The notes. The default is no.
    pub notes: Value<bool>,
    /// What else the file contains here.
    pub unknown: Unknown,
}

/// The icons that are part of the database.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct CustomIcons {
    /// The icons in the order of the file.
    pub icons: Vec<CustomIcon>,
    /// What else the file contains here.
    pub unknown: Unknown,
}

/// An icon that is part of the database.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct CustomIcon {
    /// What groups and entries refer to. `None` if the file has an icon
    /// without it; nothing can refer to such an icon, but it is kept.
    pub uuid: Option<Uuid>,
    /// The image in the format of its file. It comes from anywhere and is
    /// not checked here.
    pub data: Value<Arc<SecretBytes>>,
    /// The name of the icon.
    pub name: Option<SharedText>,
    /// When the icon was changed.
    pub last_modified: Value<Time>,
    /// What else the file contains here.
    pub unknown: Unknown,
}

impl MemoryProtection {
    /// A copy that reports a lack of memory, unlike [`Clone::clone`].
    pub(crate) fn copy(&self) -> Result<Self> {
        Ok(Self {
            title: self.title.clone(),
            user_name: self.user_name.clone(),
            password: self.password.clone(),
            url: self.url.clone(),
            notes: self.notes.clone(),
            unknown: self.unknown.copy()?,
        })
    }
}

impl CustomIcon {
    /// A copy that reports a lack of memory, unlike [`Clone::clone`].
    pub(crate) fn copy(&self) -> Result<Self> {
        Ok(Self {
            uuid: self.uuid,
            data: self.data.clone(),
            name: self.name.clone(),
            last_modified: self.last_modified.clone(),
            unknown: self.unknown.copy()?,
        })
    }
}

/// Items of the history of an entry that the original keeps by default.
const DEFAULT_HISTORY_MAX_ITEMS: i32 = 10;

/// Size of the history of an entry in bytes that the original keeps by
/// default.
const DEFAULT_HISTORY_MAX_SIZE: i64 = 6 << 20;

/// The number that stands for "no limit" and "never".
const UNLIMITED: i64 = -1;

impl Meta {
    /// Days after which old versions of entries are deleted when the database
    /// is tidied up.
    #[must_use]
    pub fn maintenance_history_days(&self) -> u32 {
        self.maintenance_history_days.get_or(365)
    }

    /// Days after which another master key is recommended. `None` means never.
    #[must_use]
    pub fn master_key_change_recommended_after(&self) -> Option<u64> {
        limit(self.master_key_change_recommended.get_or(UNLIMITED))
    }

    /// Days after which another master key is demanded. `None` means never.
    #[must_use]
    pub fn master_key_change_forced_after(&self) -> Option<u64> {
        limit(self.master_key_change_forced.get_or(UNLIMITED))
    }

    /// Whether another master key is demanded once, right after the database
    /// has been opened.
    #[must_use]
    pub fn is_master_key_change_forced_once(&self) -> bool {
        self.master_key_change_forced_once.get_or(false)
    }

    /// Whether the database asks for a standard field with this name to be
    /// protected. Always `false` for other names: each of those fields has a
    /// mark of its own.
    #[must_use]
    pub fn protects(&self, field: &str) -> bool {
        let settings = self.memory_protection.as_ref();
        let value = |get: fn(&MemoryProtection) -> &Value<bool>, default| {
            settings.map_or(default, |settings| get(settings).get_or(default))
        };
        match field {
            field_name::TITLE => value(|settings| &settings.title, false),
            field_name::USER_NAME => value(|settings| &settings.user_name, false),
            field_name::PASSWORD => value(|settings| &settings.password, true),
            field_name::URL => value(|settings| &settings.url, false),
            field_name::NOTES => value(|settings| &settings.notes, false),
            _ => false,
        }
    }

    /// The image of the custom icon with this identifier. If there are
    /// several, the last one counts.
    #[must_use]
    pub fn custom_icon(&self, uuid: Uuid) -> Option<&CustomIcon> {
        let icons = self.custom_icons.as_ref()?;
        let mut found = icons.icons.iter().rev();
        found.find(|icon| icon.uuid == Some(uuid))
    }

    /// Whether deleted objects are moved to the recycle bin.
    #[must_use]
    pub fn is_recycle_bin_enabled(&self) -> bool {
        self.recycle_bin_enabled.get_or(true)
    }

    /// The group that is the recycle bin. `None` if it has to be created when
    /// it is needed.
    #[must_use]
    pub fn recycle_bin(&self) -> Option<Uuid> {
        reference(&self.recycle_bin)
    }

    /// The group with the templates for new entries.
    #[must_use]
    pub fn entry_templates_group(&self) -> Option<Uuid> {
        reference(&self.entry_templates_group)
    }

    /// Most old versions that an entry keeps. `None` means any number.
    ///
    /// A number that cannot be read counts as "any number", as in the
    /// original: the other choice would delete something.
    #[must_use]
    pub fn history_max_items(&self) -> Option<u64> {
        match self.history_max_items {
            Value::Absent => limit(i64::from(DEFAULT_HISTORY_MAX_ITEMS)),
            Value::Known(items) => limit(i64::from(items)),
            Value::Unreadable(_) => None,
        }
    }

    /// Largest estimated size in bytes of the old versions of an entry. The
    /// newest one stays even if it alone is larger, unless the limit is zero.
    /// `None` means any size, also if the number cannot be read, see
    /// [`Meta::history_max_items`].
    #[must_use]
    pub fn history_max_size(&self) -> Option<u64> {
        match self.history_max_size {
            Value::Absent => limit(DEFAULT_HISTORY_MAX_SIZE),
            Value::Known(size) => limit(size),
            Value::Unreadable(_) => None,
        }
    }
}

/// Negative numbers mean that there is no limit.
fn limit(number: i64) -> Option<u64> {
    u64::try_from(number).ok()
}

/// The object that is meant. The identifier of zeros means none.
pub(super) fn reference(value: &Value<Uuid>) -> Option<Uuid> {
    value.get().filter(|uuid| !uuid.is_zero())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_values_have_the_defaults_of_the_original() {
        let meta = Meta::default();
        assert_eq!(meta.maintenance_history_days(), 365);
        assert_eq!(meta.master_key_change_recommended_after(), None);
        assert_eq!(meta.master_key_change_forced_after(), None);
        assert!(!meta.is_master_key_change_forced_once());
        assert!(meta.is_recycle_bin_enabled());
        assert_eq!(meta.recycle_bin(), None);
        assert_eq!(meta.entry_templates_group(), None);
        assert_eq!(meta.history_max_items(), Some(10));
        assert_eq!(meta.history_max_size(), Some(6_291_456));
        let protected = field_name::STANDARD.map(|name| meta.protects(name));
        assert_eq!(protected, [false, false, true, false, false]);
        assert!(!meta.protects("Other"));
    }

    #[test]
    fn unreadable_limits_of_the_history_delete_nothing() {
        let meta = Meta {
            history_max_items: Value::Unreadable("many".into()),
            history_max_size: Value::Unreadable("much".into()),
            maintenance_history_days: Value::Unreadable("long".into()),
            ..Meta::default()
        };
        assert_eq!(meta.history_max_items(), None);
        assert_eq!(meta.history_max_size(), None);
        assert_eq!(meta.maintenance_history_days(), 365);
    }

    #[test]
    fn known_values() {
        let meta = Meta {
            history_max_items: 3.into(),
            history_max_size: (-1).into(),
            master_key_change_recommended: 0.into(),
            recycle_bin: Uuid::ZERO.into(),
            entry_templates_group: Uuid::from_bytes([1; 16]).into(),
            memory_protection: Some(MemoryProtection {
                password: false.into(),
                notes: true.into(),
                url: Value::Unreadable("true".into()),
                ..MemoryProtection::default()
            }),
            ..Meta::default()
        };
        assert_eq!(meta.history_max_items(), Some(3));
        assert_eq!(meta.history_max_size(), None);
        assert_eq!(meta.master_key_change_recommended_after(), Some(0));
        assert_eq!(meta.recycle_bin(), None);
        assert_eq!(
            meta.entry_templates_group(),
            Some(Uuid::from_bytes([1; 16]))
        );
        let protected = field_name::STANDARD.map(|name| meta.protects(name));
        assert_eq!(protected, [false, false, false, false, true]);
    }

    #[test]
    fn icons_are_found_by_their_identifier() {
        let icon = |uuid: Option<[u8; 16]>, name: &str| CustomIcon {
            uuid: uuid.map(Uuid::from_bytes),
            name: Some(name.into()),
            ..CustomIcon::default()
        };
        let meta = Meta {
            custom_icons: Some(CustomIcons {
                icons: vec![
                    icon(Some([1; 16]), "first"),
                    icon(Some([1; 16]), "second"),
                    icon(None, "none"),
                ],
                unknown: Unknown::default(),
            }),
            ..Meta::default()
        };
        let found = meta.custom_icon(Uuid::from_bytes([1; 16])).unwrap();
        assert_eq!(found.name, Some("second".into()));
        assert!(meta.custom_icon(Uuid::ZERO).is_none());
    }
}
