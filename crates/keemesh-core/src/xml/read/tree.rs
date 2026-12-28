//! Reads the groups, the entries in them and the deleted objects.

use super::{Reader, is_marked_as_protected, problem, protection};
use crate::{
    error::{DocumentProblem, Result},
    kdbx::{LimitKind, check},
    memory::{push, trim},
    model::{
        Association, AttachedFile, AutoType, Database, DeletedObject, DeletedObjects, Entry,
        EntryVersion, Field, Group, History, Times, Unknown, Uuid, Value,
    },
    secret::SharedText,
    xml::{
        MAX_GROUP_DEPTH,
        names::{CUSTOM_ICON, LAST_ACCESSED, LOCATION_CHANGED, PREVIOUS_PARENT, USAGE_COUNT},
        tokens::Tag,
        weight,
    },
};

/// A group whose end has not been read yet.
struct OpenGroup {
    group: Group,
    uuid: Option<Uuid>,
}

/// The complete group. One without an identifier has the one of zeros until
/// the whole tree is there, see [`super::identify`].
fn finish_group(open: OpenGroup) -> Group {
    let mut group = open.group;
    group.uuid = open.uuid.unwrap_or(Uuid::ZERO);
    group.entries.shrink_to_fit();
    group.groups.shrink_to_fit();
    group
}

/// Gives earlier versions without an identifier the one of their entry.
pub(super) fn name_versions(entry: &mut Entry) {
    let uuid = entry.uuid();
    let history = entry.history.iter_mut();
    for version in history.flat_map(|history| &mut history.versions) {
        if version.uuid.is_zero() {
            version.uuid = uuid;
        }
    }
}

impl<'a> Reader<'a> {
    /// Reads the tree. The other parts of the database are still empty.
    pub(super) fn root(&mut self, tag: &Tag<'a>) -> Result<Database> {
        let mut unknown = Unknown::default();
        self.keep_attributes(tag, &mut unknown)?;
        let mut root: Option<Group> = None;
        let mut deleted_objects: Option<DeletedObjects> = None;
        while let Some(child) = self.child(&mut unknown)? {
            match child.name {
                "Group" if root.is_some() => return Err(problem(DocumentProblem::Repeated)),
                "Group" => root = Some(self.tree(&child)?),
                "DeletedObjects" => {
                    self.note_repeated(deleted_objects.is_some());
                    self.deleted_objects(&child, deleted_objects.get_or_insert_default())?;
                }
                _ => self.keep(child, &mut unknown)?,
            }
        }
        let mut database = Database::new(root.ok_or(problem(DocumentProblem::NoGroups))?);
        database.deleted_objects = deleted_objects;
        database.root_unknown = unknown;
        Ok(database)
    }

    /// Reads a group with everything in it. The groups that are open are kept
    /// in a list, so that their number costs no stack.
    fn tree(&mut self, tag: &Tag<'a>) -> Result<Group> {
        let mut open = vec![self.start_group(tag)?];
        while let Some(current) = open.last_mut() {
            match self.child(&mut current.group.unknown)? {
                Some(child) if child.name == "Group" => {
                    let depth = open.len().saturating_add(1);
                    let depth = u64::try_from(depth).unwrap_or(u64::MAX);
                    check(LimitKind::GroupDepth, depth, MAX_GROUP_DEPTH)?;
                    open.push(self.start_group(&child)?);
                }
                Some(child) => self.group_part(child, current)?,
                None => {
                    let Some(done) = open.pop() else { break };
                    let done = finish_group(done);
                    match open.last_mut() {
                        Some(parent) => push(&mut parent.group.groups, done)?,
                        None => return Ok(done),
                    }
                }
            }
        }
        // The list is never empty at the start of the loop.
        Err(problem(DocumentProblem::NoGroups))
    }

    fn start_group(&mut self, tag: &Tag<'a>) -> Result<OpenGroup> {
        self.budget.charge(weight::GROUP)?;
        let mut group = Group::with_uuid(Uuid::ZERO);
        self.keep_attributes(tag, &mut group.unknown)?;
        Ok(OpenGroup { group, uuid: None })
    }

    /// Reads a part of a group that is not a group itself.
    fn group_part(&mut self, child: Tag<'a>, open: &mut OpenGroup) -> Result<()> {
        let group = &mut open.group;
        let unknown = &mut group.unknown;
        let tag = &child;
        match child.name {
            "UUID" => self.uuid(tag, &mut open.uuid, unknown),
            "Name" => self.value(tag, &mut group.name, unknown),
            "Notes" => self.value(tag, &mut group.notes, unknown),
            "IconID" => self.value(tag, &mut group.icon, unknown),
            CUSTOM_ICON => self.icon_reference(tag, &mut group.custom_icon, unknown),
            "Times" => {
                self.note_repeated(group.times.is_some());
                self.times(tag, group.times.get_or_insert_default())
            }
            "IsExpanded" => self.value(tag, &mut group.expanded, unknown),
            "DefaultAutoTypeSequence" => {
                self.value(tag, &mut group.default_auto_type_sequence, unknown)
            }
            "EnableAutoType" => self.value(tag, &mut group.auto_type_enabled, unknown),
            "EnableSearching" => self.value(tag, &mut group.searching_enabled, unknown),
            "LastTopVisibleEntry" => self.value(tag, &mut group.last_top_visible_entry, unknown),
            PREVIOUS_PARENT => self.value(tag, &mut group.previous_parent, unknown),
            "Tags" => self.value(tag, &mut group.tags, unknown),
            "CustomData" => {
                self.note_repeated(group.custom_data.is_some());
                self.custom_data(tag, group.custom_data.get_or_insert_default())
            }
            "Entry" => {
                let entry = self.entry(tag)?;
                push(&mut group.entries, entry)?;
                Ok(())
            }
            _ => self.keep(child, unknown),
        }
    }

    fn entry(&mut self, tag: &Tag<'a>) -> Result<Entry> {
        self.budget.charge(weight::ENTRY)?;
        let mut history = None;
        let (mut current, uuid) = self.version(tag, Some(&mut history))?;
        current.uuid = uuid.unwrap_or(Uuid::ZERO);
        let mut entry = Entry { current, history };
        name_versions(&mut entry);
        Ok(entry)
    }

    /// Reads one version of an entry. Only the current one has a history. The
    /// identifier can be missing; the caller decides what that means.
    fn version(
        &mut self,
        tag: &Tag<'a>,
        mut history: Option<&mut Option<History>>,
    ) -> Result<(EntryVersion, Option<Uuid>)> {
        let mut version = EntryVersion::with_uuid(Uuid::ZERO);
        let mut uuid = None;
        let mut unknown = Unknown::default();
        let other = &mut unknown;
        self.keep_attributes(tag, other)?;
        while let Some(child) = self.child(other)? {
            let tag = &child;
            match child.name {
                "UUID" => self.uuid(tag, &mut uuid, other)?,
                "IconID" => self.value(tag, &mut version.icon, other)?,
                CUSTOM_ICON => {
                    self.icon_reference(tag, &mut version.custom_icon, other)?;
                }
                "ForegroundColor" => self.value(tag, &mut version.foreground, other)?,
                "BackgroundColor" => self.value(tag, &mut version.background, other)?,
                "OverrideURL" => self.value(tag, &mut version.override_url, other)?,
                "QualityCheck" => self.value(tag, &mut version.quality_check, other)?,
                "Tags" => self.value(tag, &mut version.tags, other)?,
                PREVIOUS_PARENT => {
                    self.value(tag, &mut version.previous_parent, other)?;
                }
                "Times" => {
                    self.note_repeated(version.times.is_some());
                    self.times(tag, version.times.get_or_insert_default())?;
                }
                "String" => {
                    let field = self.field(tag)?;
                    push(&mut version.fields, field)?;
                }
                "Binary" => {
                    let file = self.attached_file(tag)?;
                    push(&mut version.attachments, file)?;
                }
                "AutoType" => {
                    self.note_repeated(version.auto_type.is_some());
                    self.auto_type(tag, version.auto_type.get_or_insert_default())?;
                }
                "CustomData" => {
                    self.note_repeated(version.custom_data.is_some());
                    self.custom_data(tag, version.custom_data.get_or_insert_default())?;
                }
                "History" => match history.as_deref_mut() {
                    Some(history) => {
                        self.note_repeated(history.is_some());
                        self.history(tag, history.get_or_insert_default())?;
                    }
                    // An earlier version has no history of its own.
                    None => self.keep(child, other)?,
                },
                _ => self.keep(child, other)?,
            }
        }
        version.fields.shrink_to_fit();
        version.attachments.shrink_to_fit();
        version.unknown = unknown;
        Ok((version, uuid))
    }

    fn history(&mut self, tag: &Tag<'a>, history: &mut History) -> Result<()> {
        let before = history.versions.len();
        self.keep_attributes(tag, &mut history.unknown)?;
        while let Some(child) = self.child(&mut history.unknown)? {
            if child.name == "Entry" {
                self.budget.charge(weight::VERSION)?;
                let (mut version, uuid) = self.version(&child, None)?;
                version.uuid = uuid.unwrap_or(Uuid::ZERO);
                push(&mut history.versions, version)?;
            } else {
                self.keep(child, &mut history.unknown)?;
            }
        }
        trim(&mut history.versions, before);
        Ok(())
    }

    /// A reference to a custom icon. The one of zeros means that there is
    /// none, which is the same as no element.
    fn icon_reference(
        &mut self,
        tag: &Tag<'a>,
        icon: &mut Value<Uuid>,
        unknown: &mut Unknown,
    ) -> Result<()> {
        self.value(tag, icon, unknown)?;
        if icon.get() == Some(Uuid::ZERO) && unknown.value_attributes(tag.name).is_empty() {
            *icon = Value::Absent;
        }
        Ok(())
    }

    fn times(&mut self, tag: &Tag<'a>, times: &mut Times) -> Result<()> {
        let unknown = &mut times.unknown;
        self.keep_attributes(tag, unknown)?;
        while let Some(child) = self.child(unknown)? {
            let tag = &child;
            match child.name {
                "CreationTime" => self.value(tag, &mut times.created, unknown)?,
                "LastModificationTime" => self.value(tag, &mut times.last_modified, unknown)?,
                LAST_ACCESSED => self.value(tag, &mut times.last_accessed, unknown)?,
                "ExpiryTime" => self.value(tag, &mut times.expiry, unknown)?,
                "Expires" => self.value(tag, &mut times.expires, unknown)?,
                USAGE_COUNT => self.value(tag, &mut times.usage_count, unknown)?,
                LOCATION_CHANGED => self.value(tag, &mut times.location_changed, unknown)?,
                _ => self.keep(child, unknown)?,
            }
        }
        Ok(())
    }

    fn field(&mut self, tag: &Tag<'a>) -> Result<Field> {
        self.budget.charge(weight::FIELD)?;
        let mut field = Field::default();
        let unknown = &mut field.unknown;
        let mut name: Option<SharedText> = None;
        let mut value: Option<SharedText> = None;
        self.keep_attributes(tag, unknown)?;
        while let Some(child) = self.child(unknown)? {
            match child.name {
                "Key" => self.value(&child, &mut name, unknown)?,
                "Value" => {
                    field.protected = is_marked_as_protected(&child)?;
                    self.value_attributes(&child, value.is_some(), unknown, |attribute| {
                        Ok(protection(attribute)?.is_some())
                    })?;
                    self.fill(&child, &mut value)?;
                }
                _ => self.keep(child, unknown)?,
            }
        }
        let (Some(name), Some(value)) = (name, value) else {
            return Err(problem(DocumentProblem::Incomplete));
        };
        field.name = self.names.get(name.expose()).unwrap_or(name);
        field.value = value;
        Ok(field)
    }

    fn attached_file(&mut self, tag: &Tag<'a>) -> Result<AttachedFile> {
        self.budget.charge(weight::ATTACHED_FILE)?;
        let mut unknown = Unknown::default();
        let mut name = None;
        let mut content = None;
        self.keep_attributes(tag, &mut unknown)?;
        while let Some(child) = self.child(&mut unknown)? {
            match child.name {
                "Key" => self.value(&child, &mut name, &mut unknown)?,
                "Value" => {
                    let is_repeated = content.is_some();
                    content = Some(self.attachment_value(&child, is_repeated, &mut unknown)?);
                }
                _ => self.keep(child, &mut unknown)?,
            }
        }
        match (name, content) {
            (Some(name), Some(content)) => Ok(AttachedFile {
                name,
                content,
                unknown,
            }),
            _ => Err(problem(DocumentProblem::Incomplete)),
        }
    }

    fn auto_type(&mut self, tag: &Tag<'a>, auto_type: &mut AutoType) -> Result<()> {
        let before = auto_type.associations.len();
        let unknown = &mut auto_type.unknown;
        self.keep_attributes(tag, unknown)?;
        while let Some(child) = self.child(unknown)? {
            let tag = &child;
            match child.name {
                "Enabled" => self.value(tag, &mut auto_type.enabled, unknown)?,
                "DataTransferObfuscation" => {
                    self.value(tag, &mut auto_type.obfuscation, unknown)?;
                }
                "DefaultSequence" => {
                    self.value(tag, &mut auto_type.default_sequence, unknown)?;
                }
                "Association" => {
                    let association = self.association(tag)?;
                    push(&mut auto_type.associations, association)?;
                }
                _ => self.keep(child, unknown)?,
            }
        }
        trim(&mut auto_type.associations, before);
        Ok(())
    }

    fn association(&mut self, tag: &Tag<'a>) -> Result<Association> {
        self.budget.charge(weight::ASSOCIATION)?;
        let mut association = Association::default();
        let unknown = &mut association.unknown;
        self.keep_attributes(tag, unknown)?;
        while let Some(child) = self.child(unknown)? {
            match child.name {
                "Window" => self.value(&child, &mut association.window, unknown)?,
                "KeystrokeSequence" => self.value(&child, &mut association.sequence, unknown)?,
                _ => self.keep(child, unknown)?,
            }
        }
        Ok(association)
    }

    fn deleted_objects(&mut self, tag: &Tag<'a>, deleted: &mut DeletedObjects) -> Result<()> {
        let before = deleted.objects.len();
        self.keep_attributes(tag, &mut deleted.unknown)?;
        while let Some(child) = self.child(&mut deleted.unknown)? {
            if child.name == "DeletedObject" {
                let object = self.deleted_object(&child)?;
                push(&mut deleted.objects, object)?;
            } else {
                self.keep(child, &mut deleted.unknown)?;
            }
        }
        trim(&mut deleted.objects, before);
        Ok(())
    }

    fn deleted_object(&mut self, tag: &Tag<'a>) -> Result<DeletedObject> {
        self.budget.charge(weight::DELETED_OBJECT)?;
        let mut unknown = Unknown::default();
        let mut uuid = None;
        let mut deleted = Value::Absent;
        self.keep_attributes(tag, &mut unknown)?;
        while let Some(child) = self.child(&mut unknown)? {
            match child.name {
                "UUID" => self.uuid(&child, &mut uuid, &mut unknown)?,
                "DeletionTime" => self.value(&child, &mut deleted, &mut unknown)?,
                _ => self.keep(child, &mut unknown)?,
            }
        }
        match uuid {
            Some(uuid) if !deleted.is_absent() => Ok(DeletedObject {
                uuid,
                deleted,
                unknown,
            }),
            _ => Err(problem(DocumentProblem::Incomplete)),
        }
    }
}
