//! What two versions of a database compare instead of the content itself.
//!
//! If two devices have changed the same object in the same second, both must
//! choose the same version without asking each other: the one with the greater
//! checksum (SYNC-16a). All devices have to compute the same checksum for that,
//! also those with another version of this program. The form of the bytes below
//! is therefore fixed, and a test keeps some results.
//!
//! What a later version of the program learns to understand has been part of
//! `unknown` until then. It has to go into the checksum as before, as if it
//! still were unknown.

use core::fmt;

use super::encoding::Digester;
use crate::{
    error::Result,
    memory::collect,
    model::{
        AutoType, Colour, CustomData, CustomDataItem, CustomIcon, EntryVersion, Field, Group,
        Inheritable, Part, Times, field_name,
    },
    secret::SharedText,
    xml::{CUSTOM_ICON, LAST_ACCESSED, LOCATION_CHANGED, PREVIOUS_PARENT, USAGE_COUNT},
};

/// The checksum of a content.
///
/// The same content has the same checksum on every device. What counts as
/// content is said at [`crate::edit::is_same_content`], with two differences.
/// Here no mark counts that a value or an attachment is to be protected, and
/// nothing that another program has added to the place or the uses of an object.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Checksum(pub(super) [u8; 32]);

impl Checksum {
    /// The bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// Whoever has the checksum of a content can try passwords with it, so it is
/// not shown.
impl fmt::Debug for Checksum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Checksum(..)")
    }
}

/// The checksum of a version of an entry.
///
/// It tells the versions in the history of an entry from each other, together
/// with the time of the last modification: a program can find the version that
/// [`super::ChangedOnBothSides`] names.
///
/// # Errors
///
/// [`crate::Error::OutOfMemory`].
pub fn checksum(version: &EntryVersion) -> Result<Checksum> {
    Digester::default().version(version)
}

impl Digester {
    pub(super) fn version(&mut self, version: &EntryVersion) -> Result<Checksum> {
        self.version_with(version, true)
    }

    /// The checksum of a version as if it had no custom icon.
    pub(super) fn version_without_icon(&mut self, version: &EntryVersion) -> Result<Checksum> {
        self.version_with(version, false)
    }

    fn version_with(&mut self, version: &EntryVersion, has_icon: bool) -> Result<Checksum> {
        // Names every part, so that a new one cannot be forgotten here.
        let EntryVersion {
            uuid: _,
            icon: _,
            custom_icon: _,
            foreground,
            background,
            override_url,
            quality_check: _,
            tags: _,
            previous_parent: _,
            times,
            fields,
            attachments,
            auto_type,
            custom_data,
            unknown,
        } = version;
        self.begin(b"KeeMesh 1 entry")?;
        self.number(version.icon().into())?;
        self.uuid(version.custom_icon().filter(|_| has_icon))?;
        self.colour(foreground.as_ref())?;
        self.colour(background.as_ref())?;
        self.text(override_url.as_ref())?;
        self.flag(version.is_quality_checked())?;
        self.tags(version.tags()?)?;
        self.expiry(times.as_ref())?;
        self.fields(fields)?;
        let files = sorted(attachments, |file| file.name.expose())?;
        self.count(files.len())?;
        for file in files {
            self.str(file.name.expose())?;
            self.attachment(&file.content)?;
            self.unknown(&file.unknown)?;
        }
        self.auto_type(auto_type.as_ref())?;
        self.data(custom_data.as_ref())?;
        self.unknown_with(unknown, |value| {
            // The attributes of a reference go when the reference goes.
            let is_icon = value == CUSTOM_ICON;
            (has_icon || !is_icon) && value != PREVIOUS_PARENT
        })?;
        Ok(self.finish())
    }

    /// The checksum of the properties of a group, without what is in it.
    pub(super) fn group(&mut self, group: &Group) -> Result<Checksum> {
        self.group_with(group, true)
    }

    /// The checksum of a group as if it had no custom icon.
    pub(super) fn group_without_icon(&mut self, group: &Group) -> Result<Checksum> {
        self.group_with(group, false)
    }

    fn group_with(&mut self, group: &Group, has_icon: bool) -> Result<Checksum> {
        let Group {
            uuid: _,
            name,
            notes,
            icon: _,
            custom_icon: _,
            times,
            expanded: _,
            default_auto_type_sequence,
            auto_type_enabled,
            searching_enabled,
            last_top_visible_entry: _,
            previous_parent: _,
            tags: _,
            custom_data,
            entries: _,
            groups: _,
            unknown,
        } = group;
        let inheritable = |value: Inheritable| match value {
            Inheritable::Inherit => 0,
            Inheritable::Yes => 1,
            Inheritable::No => 2,
        };
        self.begin(b"KeeMesh 1 group")?;
        self.text(name.as_ref())?;
        self.text(notes.as_ref())?;
        self.number(group.icon().into())?;
        self.uuid(group.custom_icon().filter(|_| has_icon))?;
        self.expiry(times.as_ref())?;
        self.text(default_auto_type_sequence.as_ref())?;
        self.byte(inheritable(auto_type_enabled.get_or(Inheritable::Inherit)))?;
        self.byte(inheritable(searching_enabled.get_or(Inheritable::Inherit)))?;
        self.tags(group.tags()?)?;
        self.data(custom_data.as_ref())?;
        self.unknown_with(unknown, |value| {
            // The attributes of a reference go when the reference goes.
            let is_icon = value == CUSTOM_ICON;
            (has_icon || !is_icon) && value != PREVIOUS_PARENT
        })?;
        Ok(self.finish())
    }

    /// The checksum of a custom icon: image, name and what is unknown.
    pub(super) fn icon(&mut self, icon: &CustomIcon) -> Result<Checksum> {
        let CustomIcon {
            uuid: _,
            data,
            name,
            last_modified: _,
            unknown,
        } = icon;
        self.begin(b"KeeMesh 1 icon")?;
        self.value(data, |out, data| out.bytes(data.expose()))?;
        self.text(name.as_ref())?;
        self.unknown(unknown)?;
        Ok(self.finish())
    }

    /// The checksum of an item of the custom data of the database.
    pub(super) fn item(&mut self, item: &CustomDataItem) -> Result<Checksum> {
        self.begin(b"KeeMesh 1 item")?;
        self.write_item(item)?;
        Ok(self.finish())
    }

    /// The checksum of unknown elements.
    pub(super) fn parts(&mut self, parts: &[Part]) -> Result<Checksum> {
        self.begin(b"KeeMesh 1 unknown")?;
        self.elements(parts)?;
        Ok(self.finish())
    }

    /// Two colours that look alike are the same.
    pub(super) fn colour(&mut self, colour: Option<&Colour>) -> Result<()> {
        if let Some(rgb) = colour.and_then(Colour::rgb) {
            self.byte(1)?;
            rgb.into_iter().try_for_each(|part| self.byte(part))
        } else {
            self.byte(0)?;
            self.text(colour.map(Colour::text))
        }
    }

    /// The tags in the order of their texts.
    fn tags(&mut self, mut tags: Vec<&str>) -> Result<()> {
        tags.sort_unstable();
        self.count(tags.len())?;
        tags.into_iter().try_for_each(|tag| self.str(tag))
    }

    /// When the object expires, and what is unknown among its times. The place and
    /// the uses are no content, and neither are the attributes of their elements:
    /// a merge can take the values from the other side.
    fn expiry(&mut self, times: Option<&Times>) -> Result<()> {
        let default = Times::default();
        let times = times.unwrap_or(&default);
        self.optional(times.expiry.get(), Self::time)?;
        self.flag(times.expires())?;
        let is_content = |value: &str| {
            let others = [LOCATION_CHANGED, LAST_ACCESSED, USAGE_COUNT];
            !others.contains(&value)
        };
        self.unknown_with(&times.unknown, is_content)
    }

    /// The fields in the order of their names. Of several with the same name
    /// the order counts, because a program shows only one of them. A standard
    /// field without a value is the same as none.
    fn fields(&mut self, fields: &[Field]) -> Result<()> {
        let says_nothing = |field: &Field| field.value.is_empty() && field.unknown.is_empty();
        let mut fields = sorted(fields, |field| field.name.expose())?;
        for name in field_name::STANDARD {
            let mut own = fields.iter().filter(|field| field.name.expose() == name);
            if own.all(|field| says_nothing(field)) {
                fields.retain(|field| field.name.expose() != name);
            }
        }
        self.count(fields.len())?;
        for field in fields {
            let Field {
                name,
                value,
                protected: _,
                unknown,
            } = field;
            self.str(name.expose())?;
            self.str(value.expose())?;
            self.unknown(unknown)?;
        }
        Ok(())
    }

    fn auto_type(&mut self, auto_type: Option<&AutoType>) -> Result<()> {
        let default = AutoType::default();
        let auto_type = auto_type.unwrap_or(&default);
        self.flag(auto_type.is_enabled())?;
        self.signed(auto_type.obfuscation().into())?;
        self.text(auto_type.default_sequence.as_ref())?;
        self.count(auto_type.associations.len())?;
        for association in &auto_type.associations {
            self.text(association.window.as_ref())?;
            self.text(association.sequence.as_ref())?;
            self.unknown(&association.unknown)?;
        }
        self.unknown(&auto_type.unknown)
    }

    fn data(&mut self, data: Option<&CustomData>) -> Result<()> {
        let default = CustomData::default();
        let data = data.unwrap_or(&default);
        let items = sorted(&data.items, |item| {
            item.key.as_ref().map_or("", SharedText::expose)
        })?;
        self.count(items.len())?;
        for item in items {
            self.write_item(item)?;
        }
        self.unknown(&data.unknown)
    }

    fn write_item(&mut self, item: &CustomDataItem) -> Result<()> {
        let CustomDataItem {
            key,
            value,
            last_modified,
            unknown,
        } = item;
        for text in [key, value] {
            let text = text.as_ref().map(SharedText::expose);
            self.optional(text, Self::str)?;
        }
        self.value(last_modified, |out, time| out.time(*time))?;
        self.unknown(unknown)
    }
}

/// The members of a list in the order of their names. Those with the same name
/// keep their order.
pub(super) fn sorted<T>(all: &[T], name: impl Fn(&T) -> &str) -> Result<Vec<&T>> {
    let mut numbered = collect(all.iter().enumerate())?;
    numbered.sort_unstable_by(|(place, left), (other_place, right)| {
        let names = name(left).cmp(name(right));
        names.then(place.cmp(other_place))
    });
    collect(numbered.into_iter().map(|(_, member)| member))
}

#[cfg(test)]
mod tests;
