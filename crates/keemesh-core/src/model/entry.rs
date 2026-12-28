//! Entries, their fields and their history.

use super::{
    Colour, CustomData, Times, Unknown, Uuid, Value, custom_data::keep_last, meta::reference, tags,
};
use crate::{
    error::Result,
    kdbx::Attachment,
    memory::{copy_each, out_of_memory},
    secret::SharedText,
};

/// The names of the fields that every entry has. The interface shows them
/// under translated names.
pub mod field_name {
    /// The title.
    pub const TITLE: &str = "Title";
    /// The user name.
    pub const USER_NAME: &str = "UserName";
    /// The password.
    pub const PASSWORD: &str = "Password";
    /// The address.
    pub const URL: &str = "URL";
    /// The notes.
    pub const NOTES: &str = "Notes";
    /// All of them.
    pub const STANDARD: [&str; 5] = [TITLE, USER_NAME, PASSWORD, URL, NOTES];
}

/// An entry with its history.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Entry {
    /// The entry as it is now.
    pub current: EntryVersion,
    /// The versions before, or `None` if the file has no list for them.
    pub history: Option<History>,
}

/// The earlier versions of an entry.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct History {
    /// The versions in the order of the file, usually the oldest first.
    pub versions: Vec<EntryVersion>,
    /// What else the file contains here.
    pub unknown: Unknown,
}

/// The content of an entry at one time.
///
/// Texts are `None` if the file does not contain them. The accessors give the
/// default values of the original for everything that is absent.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct EntryVersion {
    /// What the entry is recognised by. It never changes and is the same in
    /// all versions.
    pub uuid: Uuid,
    /// See [`EntryVersion::icon`].
    pub icon: Value<u32>,
    /// See [`EntryVersion::custom_icon`].
    pub custom_icon: Value<Uuid>,
    /// The colour of the text in lists.
    pub foreground: Option<Colour>,
    /// The colour behind the text in lists.
    pub background: Option<Colour>,
    /// What is opened instead of the address.
    pub override_url: Option<SharedText>,
    /// See [`EntryVersion::is_quality_checked`].
    pub quality_check: Value<bool>,
    /// The tags as they stand in the file, see [`EntryVersion::tags`].
    pub tags: Option<SharedText>,
    /// See [`EntryVersion::previous_parent`].
    pub previous_parent: Value<Uuid>,
    /// The times of the entry.
    pub times: Option<Times>,
    /// The fields in the order of the file.
    pub fields: Vec<Field>,
    /// The attachments in the order of the file.
    pub attachments: Vec<AttachedFile>,
    /// How the entry is typed into other programs.
    pub auto_type: Option<AutoType>,
    /// Data of plugins and other programs.
    pub custom_data: Option<CustomData>,
    /// What else the file contains here.
    pub unknown: Unknown,
}

/// A field of an entry.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Field {
    /// The name.
    pub name: SharedText,
    /// The value.
    pub value: SharedText,
    /// Whether the field is marked as protected. A standard field is also
    /// protected if [`super::Meta::protects`] says so.
    pub protected: bool,
    /// What else the file contains here.
    pub unknown: Unknown,
}

/// An attachment of an entry.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct AttachedFile {
    /// The name.
    pub name: SharedText,
    /// The content. Entries with the same content share it.
    pub content: Attachment,
    /// What else the file contains here.
    pub unknown: Unknown,
}

/// How an entry is typed into other programs.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct AutoType {
    /// See [`AutoType::is_enabled`].
    pub enabled: Value<bool>,
    /// See [`AutoType::obfuscation`].
    pub obfuscation: Value<i32>,
    /// The sequence, if the entry has one of its own.
    pub default_sequence: Option<SharedText>,
    /// Sequences for certain windows, in the order of the file.
    pub associations: Vec<Association>,
    /// What else the file contains here.
    pub unknown: Unknown,
}

/// A sequence for certain windows.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Association {
    /// Which windows are meant.
    pub window: Option<SharedText>,
    /// The sequence. Empty means the usual one of the entry.
    pub sequence: Option<SharedText>,
    /// What else the file contains here.
    pub unknown: Unknown,
}

impl History {
    fn copy_to_keep(&self) -> Result<Self> {
        Ok(Self {
            versions: copy_each(&self.versions, EntryVersion::copy_to_keep)?,
            unknown: self.unknown.copy()?,
        })
    }
}

impl Entry {
    /// A copy with all versions, see [`EntryVersion::copy_to_keep`].
    pub(crate) fn copy_to_keep(&self) -> Result<Self> {
        let history = self.history.as_ref();
        Ok(Self {
            current: self.current.copy_to_keep()?,
            history: history.map(History::copy_to_keep).transpose()?,
        })
    }

    /// An empty entry with nothing but its identifier.
    #[must_use]
    pub fn with_uuid(uuid: Uuid) -> Self {
        Self {
            current: EntryVersion::with_uuid(uuid),
            history: None,
        }
    }

    /// A new empty entry.
    ///
    /// # Errors
    ///
    /// [`crate::Error::NoRandomNumbers`] if there is no identifier for it.
    pub fn new() -> Result<Self> {
        Ok(Self::with_uuid(Uuid::new_random()?))
    }

    /// The identifier.
    #[must_use]
    pub fn uuid(&self) -> Uuid {
        self.current.uuid
    }

    /// The versions before the current one.
    #[must_use]
    pub fn earlier_versions(&self) -> &[EntryVersion] {
        self.history
            .as_ref()
            .map_or(&[], |history| &history.versions)
    }

    /// The current version, then the earlier ones.
    pub fn versions(&self) -> impl Iterator<Item = &EntryVersion> {
        core::iter::once(&self.current).chain(self.earlier_versions())
    }
}

/// How many fields or attachments an editor can add to a copy of an entry
/// before the list of them has to move.
const ROOM: usize = 16;

impl Field {
    pub(crate) fn copy(&self) -> Result<Self> {
        Ok(Self {
            name: self.name.clone(),
            value: self.value.clone(),
            protected: self.protected,
            unknown: self.unknown.copy()?,
        })
    }
}

impl AttachedFile {
    pub(crate) fn copy(&self) -> Result<Self> {
        Ok(Self {
            name: self.name.clone(),
            content: self.content.clone(),
            unknown: self.unknown.copy()?,
        })
    }
}

impl Association {
    fn copy(&self) -> Result<Self> {
        Ok(Self {
            window: self.window.clone(),
            sequence: self.sequence.clone(),
            unknown: self.unknown.copy()?,
        })
    }
}

impl EntryVersion {
    /// A copy, for example for an editor. It shares all texts and contents.
    ///
    /// An entry from a file can have millions of fields, and
    /// [`Clone::clone`] ends the program if there is no memory for the list
    /// of them. This reports it, and it leaves room for a few new fields and
    /// attachments.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub fn copy(&self) -> Result<Self> {
        let mut copy = self.copy_to_keep()?;
        copy.fields.try_reserve(ROOM).map_err(out_of_memory)?;
        copy.attachments.try_reserve(ROOM).map_err(out_of_memory)?;
        Ok(copy)
    }

    /// A copy as [`EntryVersion::copy`] makes it, but without the room for
    /// more. A database can have hundreds of thousands of versions, and the
    /// room would take more memory than what is in them.
    pub(crate) fn copy_to_keep(&self) -> Result<Self> {
        Ok(Self {
            uuid: self.uuid,
            icon: self.icon.clone(),
            custom_icon: self.custom_icon.clone(),
            foreground: self.foreground.clone(),
            background: self.background.clone(),
            override_url: self.override_url.clone(),
            quality_check: self.quality_check.clone(),
            tags: self.tags.clone(),
            previous_parent: self.previous_parent.clone(),
            times: self.times.as_ref().map(Times::copy).transpose()?,
            fields: copy_each(&self.fields, Field::copy)?,
            attachments: copy_each(&self.attachments, AttachedFile::copy)?,
            auto_type: self.auto_type.as_ref().map(AutoType::copy).transpose()?,
            custom_data: self
                .custom_data
                .as_ref()
                .map(CustomData::copy)
                .transpose()?,
            unknown: self.unknown.copy()?,
        })
    }

    /// A version with nothing but its identifier.
    #[must_use]
    pub fn with_uuid(uuid: Uuid) -> Self {
        Self {
            uuid,
            icon: Value::Absent,
            custom_icon: Value::Absent,
            foreground: None,
            background: None,
            override_url: None,
            quality_check: Value::Absent,
            tags: None,
            previous_parent: Value::Absent,
            times: None,
            fields: Vec::new(),
            attachments: Vec::new(),
            auto_type: None,
            custom_data: None,
            unknown: Unknown::default(),
        }
    }

    /// The field with this name. If there are several, the last one counts,
    /// as in the original (KDBX-12).
    #[must_use]
    pub fn field(&self, name: &str) -> Option<&Field> {
        let mut fields = self.fields.iter().rev();
        fields.find(|field| field.name.expose() == name)
    }

    /// The value of a field, empty if there is no such field.
    #[must_use]
    pub fn text(&self, name: &str) -> &str {
        self.field(name).map_or("", |field| field.value.expose())
    }

    /// The title, empty if there is none.
    #[must_use]
    pub fn title(&self) -> &str {
        self.text(field_name::TITLE)
    }

    /// Sets the value of a field and removes further fields with the same
    /// name. An existing field keeps its mark. A new one is added at the end
    /// and marked as protected if `protected` says so.
    pub fn set_field(&mut self, name: &str, value: SharedText, protected: bool) {
        let last = keep_last(&mut self.fields, |field| field.name.expose() == name);
        if let Some(field) = last {
            field.value = value;
        } else {
            self.fields.push(Field {
                name: SharedText::from(name),
                value,
                protected,
                unknown: Unknown::default(),
            });
        }
    }

    /// The attachment with this name. If there are several, the last one
    /// counts.
    #[must_use]
    pub fn attachment(&self, name: &str) -> Option<&AttachedFile> {
        let mut attachments = self.attachments.iter().rev();
        attachments.find(|file| file.name.expose() == name)
    }

    /// Sets the content of an attachment and removes further attachments with
    /// the same name. A new one is added at the end.
    pub fn set_attachment(&mut self, name: &str, content: Attachment) {
        let last = keep_last(&mut self.attachments, |file| file.name.expose() == name);
        if let Some(file) = last {
            file.content = content;
        } else {
            self.attachments.push(AttachedFile {
                name: SharedText::from(name),
                content,
                unknown: Unknown::default(),
            });
        }
    }

    /// The number of the built-in icon. The number comes from the file and
    /// can be one that this program has no icon for.
    #[must_use]
    pub fn icon(&self) -> u32 {
        self.icon.get_or(0)
    }

    /// The custom icon, which replaces the built-in one.
    #[must_use]
    pub fn custom_icon(&self) -> Option<Uuid> {
        reference(&self.custom_icon)
    }

    /// Whether the program tells the user about a weak password.
    #[must_use]
    pub fn is_quality_checked(&self) -> bool {
        self.quality_check.get_or(true)
    }

    /// The group in which the entry was before it was moved.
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

    /// Sets the tags, see [`super::Group::set_tags`].
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub fn set_tags(&mut self, tags: &[&str]) -> Result<()> {
        self.tags = Some(tags::join(tags)?);
        Ok(())
    }
}

impl AutoType {
    /// A copy that reports a lack of memory, unlike [`Clone::clone`].
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub fn copy(&self) -> Result<Self> {
        Ok(Self {
            enabled: self.enabled.clone(),
            obfuscation: self.obfuscation.clone(),
            default_sequence: self.default_sequence.clone(),
            associations: copy_each(&self.associations, Association::copy)?,
            unknown: self.unknown.copy()?,
        })
    }

    /// Whether the entry can be typed at all.
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.enabled.get_or(true)
    }

    /// How the typing is disguised: 0 means not at all, 1 through two
    /// channels. Other numbers are kept and mean nothing to this program.
    #[must_use]
    pub fn obfuscation(&self) -> i32 {
        self.obfuscation.get_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secret::SecretBytes;

    fn version(fields: &[(&str, &str, bool)]) -> EntryVersion {
        let mut version = EntryVersion::with_uuid(Uuid::ZERO);
        version.fields = fields
            .iter()
            .map(|(name, value, protected)| Field {
                name: (*name).into(),
                value: (*value).into(),
                protected: *protected,
                unknown: Unknown::default(),
            })
            .collect();
        version
    }

    #[test]
    fn absent_values_have_the_defaults_of_the_original() {
        let version = EntryVersion::with_uuid(Uuid::ZERO);
        assert_eq!(version.title(), "");
        assert_eq!(version.icon(), 0);
        assert_eq!(version.custom_icon(), None);
        assert!(version.is_quality_checked());
        assert_eq!(version.previous_parent(), None);
        assert!(version.tags().unwrap().is_empty());
        let auto_type = AutoType::default();
        assert!(auto_type.is_enabled());
        assert_eq!(auto_type.obfuscation(), 0);
        assert!(!Times::default().expires());
    }

    #[test]
    fn the_last_field_with_a_name_counts() {
        let mut found = version(&[("A", "1", true), ("B", "2", false), ("A", "3", false)]);
        assert_eq!(found.text("A"), "3");
        assert!(found.field("C").is_none());

        found.set_field("A", "4".into(), true);
        assert_eq!(found, version(&[("B", "2", false), ("A", "4", false)]));
        found.set_field("C", "5".into(), true);
        let expected = version(&[("B", "2", false), ("A", "4", false), ("C", "5", true)]);
        assert_eq!(found, expected);
    }

    #[test]
    fn the_last_attachment_with_a_name_counts() {
        let content =
            |text: &str| Attachment::new(SecretBytes::from(text.as_bytes().to_vec()), true);
        let mut found = version(&[]);
        for text in ["1", "2"] {
            found.attachments.push(AttachedFile {
                name: "a".into(),
                content: content(text),
                unknown: Unknown::default(),
            });
        }
        assert_eq!(found.attachment("a").unwrap().content, content("2"));
        found.set_attachment("a", content("3"));
        found.set_attachment("b", content("4"));
        let names: Vec<&str> = found
            .attachments
            .iter()
            .map(|file| file.name.expose())
            .collect();
        assert_eq!(names, ["a", "b"]);
        assert_eq!(found.attachment("a").unwrap().content, content("3"));
    }

    #[test]
    fn versions_start_with_the_current_one() {
        let mut entry = Entry::new().unwrap();
        assert!(!entry.uuid().is_zero());
        entry.current = version(&[("Title", "new", false)]);
        entry.history = Some(History {
            versions: vec![version(&[("Title", "old", false)])],
            unknown: Unknown::default(),
        });
        let titles: Vec<&str> = entry.versions().map(EntryVersion::title).collect();
        assert_eq!(titles, ["new", "old"]);
    }
}
