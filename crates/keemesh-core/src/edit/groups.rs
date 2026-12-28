//! New groups and changes to the properties of groups.

use super::{
    clock::{new_times, note_change},
    entered::refuse_lossy,
    icons::drop_missing_icon,
    place::{check_group_fits, depth_of, find_group, group_at, group_at_mut},
};
use crate::{
    error::Result,
    memory::{collect, push},
    model::{Database, Group, Inheritable, Time, Uuid, Value},
    secret::SharedText,
    xml::{forget_absent_values_of_group, lossy_texts_of_group},
};

/// What a user can change about a group.
///
/// The values are those that a program shows: what a group does not say has
/// the default of the original.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupProperties {
    /// The name.
    pub name: SharedText,
    /// Notes about the group.
    pub notes: SharedText,
    /// The number of the built-in icon.
    pub icon: u32,
    /// The custom icon, which replaces the built-in one.
    pub custom_icon: Option<Uuid>,
    /// Whether the group expires at all.
    pub expires: bool,
    /// When the group expires, if it does.
    pub expiry: Option<Time>,
    /// The auto-type sequence for the entries in the group. Empty means the
    /// one of the group above.
    pub default_auto_type_sequence: SharedText,
    /// Whether auto-type works for the entries in the group.
    pub auto_type_enabled: Inheritable,
    /// Whether a search looks into the group.
    pub searching_enabled: Inheritable,
    /// The tags. [`GroupProperties::of`] sorts them; their order does not
    /// matter.
    pub tags: Vec<SharedText>,
}

impl Default for GroupProperties {
    /// The properties of a new group without a name.
    fn default() -> Self {
        Self::without_tags(&Group::with_uuid(Uuid::ZERO))
    }
}

impl GroupProperties {
    /// The properties that a group has.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`]: a file can hold millions of tags.
    pub fn of(group: &Group) -> Result<Self> {
        Ok(Self {
            tags: sorted_tags(group.tags.as_ref())?,
            ..Self::without_tags(group)
        })
    }

    /// The same properties with other tags.
    fn with_tags(&self, tags: Vec<SharedText>) -> Self {
        Self {
            name: self.name.clone(),
            notes: self.notes.clone(),
            icon: self.icon,
            custom_icon: self.custom_icon,
            expires: self.expires,
            expiry: self.expiry,
            default_auto_type_sequence: self.default_auto_type_sequence.clone(),
            auto_type_enabled: self.auto_type_enabled,
            searching_enabled: self.searching_enabled,
            tags,
        }
    }

    /// A copy that reports a lack of memory, unlike [`Clone::clone`].
    fn copy(&self) -> Result<Self> {
        Ok(self.with_tags(collect(self.tags.iter().cloned())?))
    }

    fn without_tags(group: &Group) -> Self {
        let times = group.times.as_ref();
        let text = |text: &Option<SharedText>| text.clone().unwrap_or_default();
        Self {
            name: text(&group.name),
            notes: text(&group.notes),
            icon: group.icon(),
            custom_icon: group.custom_icon(),
            expires: times.is_some_and(|times| times.expires()),
            expiry: times.and_then(|times| times.expiry.get()),
            default_auto_type_sequence: text(&group.default_auto_type_sequence),
            auto_type_enabled: group.auto_type_enabled.get_or(Inheritable::Inherit),
            searching_enabled: group.searching_enabled.get_or(Inheritable::Inherit),
            tags: Vec::new(),
        }
    }

    /// Checks that a file can hold the texts, if they are given to `group`.
    ///
    /// # Errors
    ///
    /// [`crate::error::EditProblem::Characters`].
    fn check_for(&self, group: &Group) -> Result<()> {
        let mut changed = Group::with_uuid(group.uuid);
        // It says which texts were encrypted and are encrypted again.
        changed.unknown = group.unknown.copy()?;
        self.give_to(&mut changed)?;
        refuse_lossy(lossy_texts_of_group(&changed), || {
            lossy_texts_of_group(group)
        })
    }

    /// Changes a group to these properties. What a program would show in the
    /// same way before and after stays in the form in which the file has it.
    /// Returns whether anything differed. After an error nothing is changed.
    fn give_to(&self, group: &mut Group) -> Result<bool> {
        let tags = as_stored(&self.tags)?;
        let wanted = self.with_tags(sorted_tags(tags.as_ref())?);
        let before = Self::of(group)?;
        if wanted == before {
            return Ok(false);
        }
        if wanted.name != before.name {
            group.name = Some(wanted.name);
        }
        if wanted.notes != before.notes {
            group.notes = Some(wanted.notes);
        }
        if wanted.icon != before.icon {
            group.icon = wanted.icon.into();
        }
        if wanted.custom_icon != before.custom_icon {
            group.custom_icon = optional(wanted.custom_icon);
        }
        if wanted.expires != before.expires {
            group.times.get_or_insert_default().expires = wanted.expires.into();
        }
        if wanted.expiry != before.expiry {
            group.times.get_or_insert_default().expiry = optional(wanted.expiry);
        }
        if wanted.default_auto_type_sequence != before.default_auto_type_sequence {
            group.default_auto_type_sequence = Some(wanted.default_auto_type_sequence);
        }
        if wanted.auto_type_enabled != before.auto_type_enabled {
            group.auto_type_enabled = wanted.auto_type_enabled.into();
        }
        if wanted.searching_enabled != before.searching_enabled {
            group.searching_enabled = wanted.searching_enabled.into();
        }
        if wanted.tags != before.tags {
            group.tags = tags;
        }
        forget_absent_values_of_group(group);
        Ok(true)
    }
}

fn optional<T>(value: Option<T>) -> Value<T> {
    value.map_or(Value::Absent, Value::Known)
}

/// The text for tags in the form of the original.
fn as_stored(tags: &[SharedText]) -> Result<Option<SharedText>> {
    let tags = collect(tags.iter().map(SharedText::expose))?;
    let mut group = Group::with_uuid(Uuid::ZERO);
    group.set_tags(&tags)?;
    Ok(group.tags)
}

fn sorted_tags(text: Option<&SharedText>) -> Result<Vec<SharedText>> {
    let mut group = Group::with_uuid(Uuid::ZERO);
    group.tags = text.cloned();
    let mut tags = group.tags()?;
    tags.sort_unstable();
    let mut copies = Vec::new();
    for tag in tags {
        push(&mut copies, SharedText::copy_of(tag)?)?;
    }
    Ok(copies)
}

/// A new group. Everything that the original always writes is there.
///
/// # Errors
///
/// [`crate::Error::NoRandomNumbers`] and [`crate::Error::OutOfMemory`].
pub(super) fn new_group(properties: &GroupProperties, now: Time) -> Result<Group> {
    let mut group = Group::with_uuid(Uuid::new_random()?);
    group.name = Some(SharedText::new());
    group.notes = Some(SharedText::new());
    group.icon = group.icon().into();
    group.times = Some(new_times(now));
    group.expanded = true.into();
    group.default_auto_type_sequence = Some(SharedText::new());
    group.auto_type_enabled = Inheritable::Inherit.into();
    group.searching_enabled = Inheritable::Inherit.into();
    group.last_top_visible_entry = Uuid::ZERO.into();
    let properties = GroupProperties {
        expiry: properties.expiry.or(Some(now)),
        ..properties.copy()?
    };
    properties.give_to(&mut group)?;
    Ok(group)
}

/// Adds a group at the end of another one and returns its identifier.
///
/// All its times are `now`, apart from an expiry that the properties name. A
/// reference to a custom icon that the database does not have is left out.
///
/// # Errors
///
/// * [`crate::error::EditProblem::UnknownObject`] and
///   [`crate::error::EditProblem::RepeatedIdentifier`] for the group above,
/// * [`crate::error::EditProblem::Characters`] if a text has characters that
///   the format cannot hold, see [`change_group`],
/// * [`crate::Error::LimitExceeded`] if the group would be too deep in the
///   tree,
/// * [`crate::Error::NoRandomNumbers`] and [`crate::Error::OutOfMemory`].
pub fn add_group(
    database: &mut Database,
    parent: Uuid,
    properties: &GroupProperties,
    now: Time,
) -> Result<Uuid> {
    let way = find_group(database, parent)?;
    properties.check_for(&Group::with_uuid(Uuid::ZERO))?;
    let mut group = new_group(properties, now)?;
    drop_missing_icon(&database.meta, &mut group.custom_icon, None);
    check_group_fits(&group, depth_of(&way).saturating_add(1), None)?;
    let uuid = group.uuid;
    push(&mut group_at_mut(&mut database.root, &way)?.groups, group)?;
    Ok(uuid)
}

/// Changes the properties of a group. Returns whether there was anything to
/// change.
///
/// `properties` are usually those of [`GroupProperties::of`] with the changes
/// in them. If nothing differs, nothing happens at all. Otherwise the group
/// was changed and used `now`, or a second after its last change if the clock
/// is behind that. A group has no history, so the values before are gone.
///
/// Whether the group is shown with the groups in it is not a property: it is
/// remembered for each device and never changes the database (UI-15).
///
/// A reference to a custom icon that the database does not have is left out,
/// unless the group has it already.
///
/// # Errors
///
/// * [`crate::error::EditProblem::UnknownObject`] and
///   [`crate::error::EditProblem::RepeatedIdentifier`],
/// * [`crate::error::EditProblem::Characters`] if a new text has characters
///   that the format cannot hold, see [`crate::xml::can_hold`],
/// * [`crate::Error::OutOfMemory`].
pub fn change_group(
    database: &mut Database,
    group: Uuid,
    properties: &GroupProperties,
    now: Time,
) -> Result<bool> {
    let way = find_group(database, group)?;
    let before = group_at(&database.root, &way)?;
    properties.check_for(before)?;
    let before = before.custom_icon();
    let mut icon = optional(properties.custom_icon);
    drop_missing_icon(&database.meta, &mut icon, before);
    let properties = GroupProperties {
        custom_icon: icon.get(),
        ..properties.copy()?
    };
    let group = group_at_mut(&mut database.root, &way)?;
    let is_changed = properties.give_to(group)?;
    if is_changed {
        note_change(group.times.get_or_insert_default(), now);
    }
    Ok(is_changed)
}
