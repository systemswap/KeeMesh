//! Groups.

use super::{CustomData, Entry, Times, Unknown, Uuid, Value, meta::reference, tags};
use crate::{error::Result, secret::SharedText};

/// The icon that the original gives a group without one.
const DEFAULT_ICON: u32 = 48;

/// A group with everything in it.
///
/// Texts are `None` if the file does not contain them. The accessors give the
/// default values of the original for everything that is absent.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Group {
    /// What the group is recognised by. It never changes.
    pub uuid: Uuid,
    /// See [`Group::name`].
    pub name: Option<SharedText>,
    /// Notes about the group.
    pub notes: Option<SharedText>,
    /// See [`Group::icon`].
    pub icon: Value<u32>,
    /// See [`Group::custom_icon`].
    pub custom_icon: Value<Uuid>,
    /// The times of the group.
    pub times: Option<Times>,
    /// See [`Group::is_expanded`].
    pub expanded: Value<bool>,
    /// The auto-type sequence for the entries in the group.
    pub default_auto_type_sequence: Option<SharedText>,
    /// Whether auto-type works for the entries in the group.
    pub auto_type_enabled: Value<Inheritable>,
    /// Whether a search looks into the group.
    pub searching_enabled: Value<Inheritable>,
    /// The entry that was at the top of the visible part of the list.
    pub last_top_visible_entry: Value<Uuid>,
    /// See [`Group::previous_parent`].
    pub previous_parent: Value<Uuid>,
    /// The tags as they stand in the file, see [`Group::tags`].
    pub tags: Option<SharedText>,
    /// Data of plugins and other programs.
    pub custom_data: Option<CustomData>,
    /// The entries in the order of the file.
    pub entries: Vec<Entry>,
    /// The groups in this one, in the order of the file.
    pub groups: Vec<Group>,
    /// What else the file contains here.
    pub unknown: Unknown,
}

/// A setting that a group can take over from the group above it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Inheritable {
    /// As in the group above. In the topmost group this means yes.
    #[default]
    Inherit,
    /// Yes, whatever the group above says.
    Yes,
    /// No, whatever the group above says.
    No,
}

impl Group {
    /// A copy without the entries and groups in it. It reports a lack of
    /// memory, unlike [`Clone::clone`].
    pub(crate) fn copy_alone(&self) -> Result<Self> {
        let custom_data = self.custom_data.as_ref();
        Ok(Self {
            uuid: self.uuid,
            name: self.name.clone(),
            notes: self.notes.clone(),
            icon: self.icon.clone(),
            custom_icon: self.custom_icon.clone(),
            times: self.times.as_ref().map(Times::copy).transpose()?,
            expanded: self.expanded.clone(),
            default_auto_type_sequence: self.default_auto_type_sequence.clone(),
            auto_type_enabled: self.auto_type_enabled.clone(),
            searching_enabled: self.searching_enabled.clone(),
            last_top_visible_entry: self.last_top_visible_entry.clone(),
            previous_parent: self.previous_parent.clone(),
            tags: self.tags.clone(),
            custom_data: custom_data.map(CustomData::copy).transpose()?,
            entries: Vec::new(),
            groups: Vec::new(),
            unknown: self.unknown.copy()?,
        })
    }

    /// An empty group with nothing but its identifier.
    #[must_use]
    pub fn with_uuid(uuid: Uuid) -> Self {
        Self {
            uuid,
            name: None,
            notes: None,
            icon: Value::Absent,
            custom_icon: Value::Absent,
            times: None,
            expanded: Value::Absent,
            default_auto_type_sequence: None,
            auto_type_enabled: Value::Absent,
            searching_enabled: Value::Absent,
            last_top_visible_entry: Value::Absent,
            previous_parent: Value::Absent,
            tags: None,
            custom_data: None,
            entries: Vec::new(),
            groups: Vec::new(),
            unknown: Unknown::default(),
        }
    }

    /// A new empty group with this name.
    ///
    /// # Errors
    ///
    /// [`crate::Error::NoRandomNumbers`] if there is no identifier for it.
    pub fn new(name: &str) -> Result<Self> {
        let mut group = Self::with_uuid(Uuid::new_random()?);
        group.name = Some(SharedText::copy_of(name)?);
        Ok(group)
    }

    /// The name, empty if there is none.
    #[must_use]
    pub fn name(&self) -> &str {
        self.name.as_ref().map_or("", SharedText::expose)
    }

    /// The number of the built-in icon. The number comes from the file and
    /// can be one that this program has no icon for.
    #[must_use]
    pub fn icon(&self) -> u32 {
        self.icon.get_or(DEFAULT_ICON)
    }

    /// The custom icon, which replaces the built-in one.
    #[must_use]
    pub fn custom_icon(&self) -> Option<Uuid> {
        reference(&self.custom_icon)
    }

    /// Whether the group is shown with the groups in it.
    #[must_use]
    pub fn is_expanded(&self) -> bool {
        self.expanded.get_or(true)
    }

    /// The group in which this one was before it was moved.
    #[must_use]
    pub fn previous_parent(&self) -> Option<Uuid> {
        reference(&self.previous_parent)
    }

    /// The tags, each one once.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`]: a file can hold millions of them.
    pub fn tags(&self) -> Result<Vec<&str>> {
        tags::split(self.tags.as_ref())
    }

    /// The tags, repeated ones as well, without a list of them.
    pub(crate) fn tag_texts(&self) -> impl Iterator<Item = &str> {
        tags::each(self.tags.as_ref())
    }

    /// Sets the tags. They are sorted, each one is taken once, and a comma or
    /// a semicolon in a tag becomes a dot, as in the original.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub fn set_tags(&mut self, tags: &[&str]) -> Result<()> {
        self.tags = Some(tags::join(tags)?);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_values_have_the_defaults_of_the_original() {
        let group = Group::with_uuid(Uuid::ZERO);
        assert_eq!(group.name(), "");
        assert_eq!(group.icon(), 48);
        assert_eq!(group.custom_icon(), None);
        assert!(group.is_expanded());
        assert_eq!(group.previous_parent(), None);
        assert!(group.tags().unwrap().is_empty());
        assert_eq!(
            group.auto_type_enabled.get_or(Inheritable::default()),
            Inheritable::Inherit
        );
    }

    #[test]
    fn a_new_group_has_an_identifier_and_no_invented_values() {
        let group = Group::new("Example").unwrap();
        assert!(!group.uuid.is_zero());
        assert_eq!(group.name(), "Example");
        let mut plain = Group::with_uuid(group.uuid);
        plain.name = Some("Example".into());
        assert_eq!(group, plain);
    }
}
