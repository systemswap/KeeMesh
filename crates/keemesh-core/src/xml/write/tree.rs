//! Writes the groups, the entries in them and the deleted objects.

use super::Writer;
use crate::{
    error::Result,
    kdbx::{LimitKind, check},
    model::{
        AttachedFile, AutoType, Colour, Database, DeletedObjects, Entry, EntryVersion, Field,
        Group, History, Meta, Times, Unknown, Uuid, Value,
    },
    secret::SharedText,
    xml::{
        MAX_GROUP_DEPTH, is_marked_in_file,
        names::{
            CUSTOM_ICON, LAST_ACCESSED, LOCATION_CHANGED, PREVIOUS_PARENT, REFERENCE, USAGE_COUNT,
            VALUE,
        },
        weight,
    },
};

impl<'d> Writer<'d> {
    pub(super) fn root(&mut self, database: &'d Database) -> Result<()> {
        self.open("Root", &database.root_unknown)?;
        self.tree(&database.root, &database.meta)?;
        if let Some(deleted) = &database.deleted_objects {
            self.deleted_objects(deleted)?;
        }
        self.close("Root", &database.root_unknown)
    }

    /// Writes a group with everything in it. The groups that are open are
    /// kept in a list, so that their number costs no stack.
    fn tree(&mut self, root: &'d Group, meta: &Meta) -> Result<()> {
        self.start_group(root, meta)?;
        let mut open = vec![(root, root.groups.iter())];
        while let Some((group, inner)) = open.last_mut() {
            if let Some(next) = inner.next() {
                let depth = u64::try_from(open.len().saturating_add(1)).unwrap_or(u64::MAX);
                check(LimitKind::GroupDepth, depth, MAX_GROUP_DEPTH)?;
                self.start_group(next, meta)?;
                open.push((next, next.groups.iter()));
            } else {
                self.close("Group", &group.unknown)?;
                open.pop();
            }
        }
        Ok(())
    }

    /// Writes everything of a group that comes in front of the groups in it.
    fn start_group(&mut self, group: &'d Group, meta: &Meta) -> Result<()> {
        self.budget.charge(weight::GROUP)?;
        let unknown = &group.unknown;
        self.open("Group", unknown)?;
        self.value("UUID", &group.uuid.into(), unknown)?;
        self.text("Name", group.name.as_ref(), unknown)?;
        self.text("Notes", group.notes.as_ref(), unknown)?;
        self.value("IconID", &group.icon, unknown)?;
        self.icon_reference(&group.custom_icon, unknown)?;
        self.times(group.times.as_ref())?;
        self.value("IsExpanded", &group.expanded, unknown)?;
        self.text(
            "DefaultAutoTypeSequence",
            group.default_auto_type_sequence.as_ref(),
            unknown,
        )?;
        self.value("EnableAutoType", &group.auto_type_enabled, unknown)?;
        self.value("EnableSearching", &group.searching_enabled, unknown)?;
        self.value(
            "LastTopVisibleEntry",
            &group.last_top_visible_entry,
            unknown,
        )?;
        self.value(PREVIOUS_PARENT, &group.previous_parent, unknown)?;
        self.text("Tags", group.tags.as_ref(), unknown)?;
        self.custom_data(group.custom_data.as_ref())?;
        for entry in &group.entries {
            self.entry(entry, meta)?;
        }
        Ok(())
    }

    fn entry(&mut self, entry: &'d Entry, meta: &Meta) -> Result<()> {
        self.budget.charge(weight::ENTRY)?;
        self.version(&entry.current, entry.history.as_ref(), meta)
    }

    fn version(
        &mut self,
        version: &'d EntryVersion,
        history: Option<&'d History>,
        meta: &Meta,
    ) -> Result<()> {
        let unknown = &version.unknown;
        self.open("Entry", unknown)?;
        self.value("UUID", &version.uuid.into(), unknown)?;
        self.value("IconID", &version.icon, unknown)?;
        self.icon_reference(&version.custom_icon, unknown)?;
        let foreground = version.foreground.as_ref().map(Colour::text);
        self.text("ForegroundColor", foreground, unknown)?;
        let background = version.background.as_ref().map(Colour::text);
        self.text("BackgroundColor", background, unknown)?;
        self.text("OverrideURL", version.override_url.as_ref(), unknown)?;
        self.value("QualityCheck", &version.quality_check, unknown)?;
        self.text("Tags", version.tags.as_ref(), unknown)?;
        self.value(PREVIOUS_PARENT, &version.previous_parent, unknown)?;
        self.times(version.times.as_ref())?;
        for field in &version.fields {
            self.field(field, meta)?;
        }
        for file in &version.attachments {
            self.attached_file(file)?;
        }
        if let Some(auto_type) = &version.auto_type {
            self.auto_type(auto_type)?;
        }
        self.custom_data(version.custom_data.as_ref())?;
        if let Some(history) = history {
            self.open("History", &history.unknown)?;
            for version in &history.versions {
                self.budget.charge(weight::VERSION)?;
                self.version(version, None, meta)?;
            }
            self.close("History", &history.unknown)?;
        }
        self.close("Entry", unknown)
    }

    /// The reference of zeros means the same as none.
    fn icon_reference(&mut self, icon: &Value<Uuid>, unknown: &Unknown) -> Result<()> {
        if icon.get() == Some(Uuid::ZERO) && unknown.value_attributes(CUSTOM_ICON).is_empty() {
            return Ok(());
        }
        self.value(CUSTOM_ICON, icon, unknown)
    }

    fn times(&mut self, times: Option<&'d Times>) -> Result<()> {
        let Some(times) = times else { return Ok(()) };
        let unknown = &times.unknown;
        self.open("Times", unknown)?;
        self.value("CreationTime", &times.created, unknown)?;
        self.value("LastModificationTime", &times.last_modified, unknown)?;
        self.value(LAST_ACCESSED, &times.last_accessed, unknown)?;
        self.value("ExpiryTime", &times.expiry, unknown)?;
        self.value("Expires", &times.expires, unknown)?;
        self.value(USAGE_COUNT, &times.usage_count, unknown)?;
        self.value(LOCATION_CHANGED, &times.location_changed, unknown)?;
        self.close("Times", unknown)
    }

    fn field(&mut self, field: &'d Field, meta: &Meta) -> Result<()> {
        self.budget.charge(weight::FIELD)?;
        let unknown = &field.unknown;
        self.open("String", unknown)?;
        self.leaf("Key", field.name.expose(), unknown)?;
        let is_protected = is_marked_in_file(field) || meta.protects(field.name.expose());
        let attributes = self.value_attributes(VALUE, unknown)?;
        self.leaf_with(VALUE, field.value.expose(), attributes, is_protected)?;
        self.close("String", unknown)
    }

    fn attached_file(&mut self, file: &'d AttachedFile) -> Result<()> {
        self.budget.charge(weight::ATTACHED_FILE)?;
        let unknown = &file.unknown;
        self.open("Binary", unknown)?;
        self.leaf("Key", file.name.expose(), unknown)?;
        let number = self.contents.number(&file.content)?;
        self.reference(number, unknown)?;
        self.close("Binary", unknown)
    }

    /// Writes the number of a content and nothing else: the content itself is
    /// in the inner header.
    fn reference(&mut self, number: usize, unknown: &Unknown) -> Result<()> {
        let attributes = self.value_attributes(VALUE, unknown)?;
        self.start_with(VALUE, attributes, &[(REFERENCE, &number.to_string())])?;
        self.end(VALUE)
    }

    fn auto_type(&mut self, auto_type: &'d AutoType) -> Result<()> {
        let unknown = &auto_type.unknown;
        self.open("AutoType", unknown)?;
        self.value("Enabled", &auto_type.enabled, unknown)?;
        self.value("DataTransferObfuscation", &auto_type.obfuscation, unknown)?;
        self.text(
            "DefaultSequence",
            auto_type.default_sequence.as_ref(),
            unknown,
        )?;
        for association in &auto_type.associations {
            self.budget.charge(weight::ASSOCIATION)?;
            let unknown = &association.unknown;
            self.open("Association", unknown)?;
            // The format demands both. The original refuses the whole file if
            // one of them is missing, even where it has overlooked an
            // association without any content in the file from before.
            for (name, text) in [
                ("Window", &association.window),
                ("KeystrokeSequence", &association.sequence),
            ] {
                let text = text.as_ref().map_or("", SharedText::expose);
                self.leaf(name, text, unknown)?;
            }
            self.close("Association", unknown)?;
        }
        self.close("AutoType", unknown)
    }

    fn deleted_objects(&mut self, deleted: &'d DeletedObjects) -> Result<()> {
        self.open("DeletedObjects", &deleted.unknown)?;
        for object in &deleted.objects {
            self.budget.charge(weight::DELETED_OBJECT)?;
            let unknown = &object.unknown;
            self.open("DeletedObject", unknown)?;
            self.value("UUID", &object.uuid.into(), unknown)?;
            // The format demands this element. A reader could take its
            // absence for damage.
            if object.deleted.is_absent() {
                self.leaf("DeletionTime", "", unknown)?;
            } else {
                self.value("DeletionTime", &object.deleted, unknown)?;
            }
            self.close("DeletedObject", unknown)?;
        }
        self.close("DeletedObjects", &deleted.unknown)
    }
}
