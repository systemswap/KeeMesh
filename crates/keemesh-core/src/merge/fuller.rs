//! What a file can lack although nobody has taken it away (SYNC-16, KDBX-05).
//!
//! An older version of the format has no place for some parts of an object, and
//! a program can drop what it does not know. Whoever saves the database that way
//! leaves the times as they are. Compared as they are, the two forms of the
//! object would look like changes on both sides in the same second, and the
//! poorer one could displace the other one.
//!
//! These are the parts:
//!
//! * everywhere: unknown elements and attributes,
//! * entries: that the quality of the password is not to be checked,
//! * groups: the tags,
//! * entries and groups: the group in which the object was before,
//! * custom icons: the name and the time of the last change,
//! * custom data: the time of the last change of an item.
//!
//! The functions here give an object what it lacks of these parts and another
//! form of it has. What both have stays as it is. So two forms belong to the
//! same version exactly if they are the same after each one was filled from the
//! other one, and then this is the fuller form.

use super::{
    encoding::Digester,
    side::{Both, Side},
    unknown::unite,
    versions::join_pairs,
};
use crate::{
    error::Result,
    memory::collect,
    model::{
        Attributes, AutoType, CustomData, CustomDataItem, CustomIcon, EntryVersion, Group, Time,
        Times, Unknown, Uuid, Value,
    },
    secret::SharedText,
    xml::{
        CUSTOM_ICON, LOCATION_CHANGED, PREVIOUS_PARENT, forget_absent_values,
        forget_absent_values_of_group,
    },
};

/// Fills unknown content. An element or an attribute that both have stays as it
/// is, whatever it holds. Returns whether anything was missing.
pub(super) fn fill_unknown(
    own: &mut Unknown,
    other: &Unknown,
    digester: &mut Digester,
) -> Result<bool> {
    if other.is_empty() || own == other {
        return Ok(false);
    }
    let both = Both {
        local: &*own,
        remote: other,
    };
    let filled = unite(&both, Side::Local, digester)?;
    let is_other = filled != *own;
    *own = filled;
    Ok(is_other)
}

/// Fills a version of an entry. The reference to a custom icon stays as it is.
pub(super) fn fill_version(
    own: &mut EntryVersion,
    other: &EntryVersion,
    digester: &mut Digester,
) -> Result<()> {
    if own.is_quality_checked() && !other.quality_check.is_absent() {
        own.quality_check.clone_from(&other.quality_check);
    }
    let references = References {
        has_same_icon: own.custom_icon() == other.custom_icon(),
        has_same_place: fill_place(
            (&mut own.previous_parent, own.times.as_ref()),
            (&other.previous_parent, other.times.as_ref()),
        ),
    };
    let mut is_filled = references.fill_unknown(&mut own.unknown, &other.unknown, digester)?;
    is_filled |= references.fill_times(&mut own.times, other.times.as_ref(), digester)?;
    join_pairs(
        &mut own.fields,
        &other.fields,
        |field| field.name.expose(),
        |own, other| fill_unknown(&mut own.unknown, &other.unknown, digester).map(drop),
    )?;
    join_pairs(
        &mut own.attachments,
        &other.attachments,
        |file| file.name.expose(),
        |own, other| fill_unknown(&mut own.unknown, &other.unknown, digester).map(drop),
    )?;
    is_filled |= fill_auto_type(&mut own.auto_type, other.auto_type.as_ref(), digester)?;
    is_filled |= fill_data(&mut own.custom_data, other.custom_data.as_ref(), digester)?;
    // The attributes can belong to a value that is missing here as well.
    if is_filled {
        forget_absent_values(own);
    }
    Ok(())
}

/// Fills a group without what is in it. The reference to a custom icon stays as
/// it is.
pub(super) fn fill_group(own: &mut Group, other: &Group, digester: &mut Digester) -> Result<()> {
    if own.tag_texts().next().is_none() && other.tags.is_some() {
        own.tags.clone_from(&other.tags);
    }
    let references = References {
        has_same_icon: own.custom_icon() == other.custom_icon(),
        has_same_place: fill_place(
            (&mut own.previous_parent, own.times.as_ref()),
            (&other.previous_parent, other.times.as_ref()),
        ),
    };
    let mut is_filled = references.fill_unknown(&mut own.unknown, &other.unknown, digester)?;
    is_filled |= references.fill_times(&mut own.times, other.times.as_ref(), digester)?;
    is_filled |= fill_data(&mut own.custom_data, other.custom_data.as_ref(), digester)?;
    if is_filled {
        forget_absent_values_of_group(own);
    }
    Ok(())
}

/// Fills a custom icon.
pub(super) fn fill_icon(
    own: &mut CustomIcon,
    other: &CustomIcon,
    digester: &mut Digester,
) -> Result<()> {
    if own.name.as_ref().is_none_or(SharedText::is_empty) && other.name.is_some() {
        own.name.clone_from(&other.name);
    }
    fill_time(&mut own.last_modified, &other.last_modified);
    fill_unknown(&mut own.unknown, &other.unknown, digester).map(drop)
}

/// Fills an item of custom data. Returns whether anything unknown was missing.
pub(super) fn fill_item(
    own: &mut CustomDataItem,
    other: &CustomDataItem,
    digester: &mut Digester,
) -> Result<bool> {
    fill_time(&mut own.last_modified, &other.last_modified);
    fill_unknown(&mut own.unknown, &other.unknown, digester)
}

fn fill_time(own: &mut Value<Time>, other: &Value<Time>) {
    if own.is_absent() {
        own.clone_from(other);
    }
}

fn fill_data(
    own: &mut Option<CustomData>,
    other: Option<&CustomData>,
    digester: &mut Digester,
) -> Result<bool> {
    let Some(other) = other else { return Ok(false) };
    if own.is_none() && other.unknown.is_empty() {
        return Ok(false);
    }
    let own = own.get_or_insert_default();
    let mut is_filled = fill_unknown(&mut own.unknown, &other.unknown, digester)?;
    join_pairs(
        &mut own.items,
        &other.items,
        |item| item.key.as_ref().map_or("", SharedText::expose),
        |own, other| {
            is_filled |= fill_item(own, other, digester)?;
            Ok(())
        },
    )?;
    Ok(is_filled)
}

fn fill_auto_type(
    own: &mut Option<AutoType>,
    other: Option<&AutoType>,
    digester: &mut Digester,
) -> Result<bool> {
    let Some(other) = other else { return Ok(false) };
    if own.is_none() && other.unknown.is_empty() {
        return Ok(false);
    }
    let own = own.get_or_insert_default();
    let mut is_filled = fill_unknown(&mut own.unknown, &other.unknown, digester)?;
    // Nothing but the place says which of them belong together.
    let pairs = own.associations.iter_mut().zip(&other.associations);
    for (own, other) in pairs {
        is_filled |= fill_unknown(&mut own.unknown, &other.unknown, digester)?;
    }
    Ok(is_filled)
}

/// Fills the group in which an object was before. It belongs to the move, so
/// both forms must have the same one. Returns whether they agree about the place
/// afterwards.
fn fill_place(
    (own, times): (&mut Value<Uuid>, Option<&Times>),
    (other, other_times): (&Value<Uuid>, Option<&Times>),
) -> bool {
    let moved = |times: Option<&Times>| times.and_then(|times| times.location_changed.get());
    if moved(times) != moved(other_times) {
        return false;
    }
    fill_previous(own, other);
    own == other
}

/// Fills the group in which an object was before the last move, for two forms of
/// the same move. A text that is no identifier says more than no group at all.
pub(super) fn fill_previous(own: &mut Value<Uuid>, other: &Value<Uuid>) {
    let says = |group: &Value<Uuid>| match group {
        Value::Absent => 0,
        Value::Known(Uuid::ZERO) => 1,
        Value::Unreadable(_) => 2,
        Value::Known(_) => 3,
    };
    if says(other) > says(own) {
        own.clone_from(other);
    }
}

/// Whether two forms have the same references. The attributes of a reference go
/// where the reference goes.
struct References {
    has_same_icon: bool,
    has_same_place: bool,
}

impl References {
    fn fill_unknown(
        &self,
        own: &mut Unknown,
        other: &Unknown,
        digester: &mut Digester,
    ) -> Result<bool> {
        if other.is_empty() {
            return Ok(false);
        }
        let icon = attributes(own, CUSTOM_ICON)?;
        let place = attributes(own, PREVIOUS_PARENT)?;
        let is_filled = fill_unknown(own, other, digester)?;
        if !self.has_same_icon {
            own.set_value_attributes(CUSTOM_ICON.into(), icon)?;
        }
        if !self.has_same_place {
            own.set_value_attributes(PREVIOUS_PARENT.into(), place)?;
        }
        Ok(is_filled)
    }

    fn fill_times(
        &self,
        own: &mut Option<Times>,
        other: Option<&Times>,
        digester: &mut Digester,
    ) -> Result<bool> {
        let Some(other) = other.filter(|other| !other.unknown.is_empty()) else {
            return Ok(false);
        };
        let own = &mut own.get_or_insert_default().unknown;
        let moved = attributes(own, LOCATION_CHANGED)?;
        let is_filled = fill_unknown(own, &other.unknown, digester)?;
        if !self.has_same_place {
            own.set_value_attributes(LOCATION_CHANGED.into(), moved)?;
        }
        Ok(is_filled)
    }
}

/// The attributes of a value.
pub(super) fn attributes(unknown: &Unknown, value: &str) -> Result<Attributes> {
    let attributes = unknown.value_attributes(value).iter();
    Attributes::new(collect(attributes.cloned())?)
}

/// A version without any of the parts that a file can lack. Two forms of the
/// same version are the same without them.
pub(super) fn bare_version(version: &EntryVersion) -> Result<EntryVersion> {
    let mut bare = version.copy_to_keep()?;
    bare.quality_check = Value::Absent;
    forget_times_of(bare.custom_data.as_mut());
    bare.change_unknown(&mut |unknown| {
        *unknown = Unknown::default();
        Ok(())
    })?;
    Ok(bare)
}

/// As [`bare_version`], for a group without what is in it.
pub(super) fn bare_group(group: &Group) -> Result<Group> {
    let mut bare = group.copy_alone()?;
    bare.tags = None;
    bare.unknown = Unknown::default();
    if let Some(times) = &mut bare.times {
        times.unknown = Unknown::default();
    }
    if let Some(data) = &mut bare.custom_data {
        data.unknown = Unknown::default();
        for item in &mut data.items {
            item.unknown = Unknown::default();
        }
    }
    forget_times_of(bare.custom_data.as_mut());
    Ok(bare)
}

fn forget_times_of(data: Option<&mut CustomData>) {
    for item in data.into_iter().flat_map(|data| &mut data.items) {
        item.last_modified = Value::Absent;
    }
}

/// Whether two versions of an entry certainly have the same of the parts that a
/// file can lack, and the same custom icon. Most versions have none of them.
pub(super) fn has_same_parts(one: &EntryVersion, other: &EntryVersion) -> bool {
    one.is_quality_checked() == other.is_quality_checked()
        && one.custom_icon() == other.custom_icon()
        && one.unknown == other.unknown
        && [one, other].into_iter().all(|version| {
            let auto_type = version.auto_type.as_ref();
            let associations = auto_type.into_iter().flat_map(|own| &own.associations);
            has_none(version.times.as_ref(), version.custom_data.as_ref())
                && version.fields.iter().all(|own| own.unknown.is_empty())
                && version.attachments.iter().all(|own| own.unknown.is_empty())
                && auto_type.is_none_or(|own| own.unknown.is_empty())
                && associations.map(|own| &own.unknown).all(Unknown::is_empty)
        })
}

/// As [`has_same_parts`], for a group.
pub(super) fn has_same_parts_of_group(one: &Group, other: &Group) -> bool {
    one.tags == other.tags
        && one.custom_icon() == other.custom_icon()
        && one.unknown == other.unknown
        && [one, other]
            .into_iter()
            .all(|group| has_none(group.times.as_ref(), group.custom_data.as_ref()))
}

/// Whether nothing in the times and in the custom data can be missing elsewhere.
fn has_none(times: Option<&Times>, data: Option<&CustomData>) -> bool {
    let is_plain =
        |item: &CustomDataItem| item.unknown.is_empty() && item.last_modified.is_absent();
    times.is_none_or(|times| times.unknown.is_empty())
        && data.is_none_or(|data| data.unknown.is_empty() && data.items.iter().all(is_plain))
}
