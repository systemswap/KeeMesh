//! Reads what a database says about itself.

use super::{Reader, count, problem};
use crate::{
    error::{DocumentProblem, Result},
    memory::{push, trim},
    model::{
        CustomData, CustomDataItem, CustomIcon, CustomIcons, MemoryProtection, Meta, Unknown, Uuid,
        Value,
    },
    xml::{names::PROTECTED, tokens::Tag, weight},
};

impl<'a> Reader<'a> {
    pub(super) fn meta(&mut self, tag: &Tag<'a>) -> Result<Meta> {
        let mut meta = Meta::default();
        let mut unknown = Unknown::default();
        let other = &mut unknown;
        self.keep_attributes(tag, other)?;
        while let Some(child) = self.child(other)? {
            let tag = &child;
            match child.name {
                "Generator" => self.value(tag, &mut meta.generator, other)?,
                // It belongs to the header of the file and was checked when
                // the file was opened. The value is read all the same,
                // because it could be a protected one. The next file has no
                // such element, so its attributes are gone.
                "HeaderHash" => {
                    let attributes = tag.attributes.iter();
                    for _ in attributes.filter(|attribute| attribute.name != PROTECTED) {
                        count(&mut self.remarks.content_without_place);
                    }
                    drop(self.text(tag)?);
                }
                "SettingsChanged" => self.value(tag, &mut meta.settings_changed, other)?,
                "DatabaseName" => self.value(tag, &mut meta.name, other)?,
                "DatabaseNameChanged" => self.value(tag, &mut meta.name_changed, other)?,
                "DatabaseDescription" => self.value(tag, &mut meta.description, other)?,
                "DatabaseDescriptionChanged" => {
                    self.value(tag, &mut meta.description_changed, other)?;
                }
                "DefaultUserName" => self.value(tag, &mut meta.default_user_name, other)?,
                "DefaultUserNameChanged" => {
                    self.value(tag, &mut meta.default_user_name_changed, other)?;
                }
                "MaintenanceHistoryDays" => {
                    self.value(tag, &mut meta.maintenance_history_days, other)?;
                }
                "Color" => self.value(tag, &mut meta.colour, other)?,
                "MasterKeyChanged" => self.value(tag, &mut meta.master_key_changed, other)?,
                "MasterKeyChangeRec" => {
                    self.value(tag, &mut meta.master_key_change_recommended, other)?;
                }
                "MasterKeyChangeForce" => {
                    self.value(tag, &mut meta.master_key_change_forced, other)?;
                }
                "MasterKeyChangeForceOnce" => {
                    self.value(tag, &mut meta.master_key_change_forced_once, other)?;
                }
                "MemoryProtection" => {
                    self.note_repeated(meta.memory_protection.is_some());
                    let settings = meta.memory_protection.get_or_insert_default();
                    self.memory_protection(tag, settings)?;
                }
                "CustomIcons" => {
                    self.note_repeated(meta.custom_icons.is_some());
                    let icons = meta.custom_icons.get_or_insert_default();
                    self.custom_icons(tag, icons)?;
                }
                "RecycleBinEnabled" => self.value(tag, &mut meta.recycle_bin_enabled, other)?,
                "RecycleBinUUID" => self.value(tag, &mut meta.recycle_bin, other)?,
                "RecycleBinChanged" => self.value(tag, &mut meta.recycle_bin_changed, other)?,
                "EntryTemplatesGroup" => {
                    self.value(tag, &mut meta.entry_templates_group, other)?;
                }
                "EntryTemplatesGroupChanged" => {
                    self.value(tag, &mut meta.entry_templates_group_changed, other)?;
                }
                "HistoryMaxItems" => self.value(tag, &mut meta.history_max_items, other)?,
                "HistoryMaxSize" => self.value(tag, &mut meta.history_max_size, other)?,
                "LastSelectedGroup" => self.value(tag, &mut meta.last_selected_group, other)?,
                "LastTopVisibleGroup" => {
                    self.value(tag, &mut meta.last_top_visible_group, other)?;
                }
                "Binaries" => self.binaries(tag)?,
                "CustomData" => {
                    self.note_repeated(meta.custom_data.is_some());
                    self.custom_data(tag, meta.custom_data.get_or_insert_default())?;
                }
                _ => self.keep(child, other)?,
            }
        }
        meta.unknown = unknown;
        Ok(meta)
    }

    /// Notes that a set of values occurs again. What is in it is added to
    /// the first one.
    pub(super) fn note_repeated(&mut self, is_repeated: bool) {
        if is_repeated {
            count(&mut self.remarks.repeated_elements);
        }
    }

    fn memory_protection(&mut self, tag: &Tag<'a>, settings: &mut MemoryProtection) -> Result<()> {
        let unknown = &mut settings.unknown;
        self.keep_attributes(tag, unknown)?;
        while let Some(child) = self.child(unknown)? {
            match child.name {
                "ProtectTitle" => self.value(&child, &mut settings.title, unknown)?,
                "ProtectUserName" => self.value(&child, &mut settings.user_name, unknown)?,
                "ProtectPassword" => self.value(&child, &mut settings.password, unknown)?,
                "ProtectURL" => self.value(&child, &mut settings.url, unknown)?,
                "ProtectNotes" => self.value(&child, &mut settings.notes, unknown)?,
                _ => self.keep(child, unknown)?,
            }
        }
        Ok(())
    }

    fn custom_icons(&mut self, tag: &Tag<'a>, icons: &mut CustomIcons) -> Result<()> {
        let before = icons.icons.len();
        self.keep_attributes(tag, &mut icons.unknown)?;
        while let Some(child) = self.child(&mut icons.unknown)? {
            if child.name == "Icon" {
                let icon = self.custom_icon(&child)?;
                push(&mut icons.icons, icon)?;
            } else {
                self.keep(child, &mut icons.unknown)?;
            }
        }
        trim(&mut icons.icons, before);
        Ok(())
    }

    fn custom_icon(&mut self, tag: &Tag<'a>) -> Result<CustomIcon> {
        self.budget.charge(weight::ICON)?;
        let mut icon = CustomIcon::default();
        let unknown = &mut icon.unknown;
        self.keep_attributes(tag, unknown)?;
        while let Some(child) = self.child(unknown)? {
            match child.name {
                "UUID" => self.uuid(&child, &mut icon.uuid, unknown)?,
                "Data" => self.value(&child, &mut icon.data, unknown)?,
                "Name" => self.value(&child, &mut icon.name, unknown)?,
                "LastModificationTime" => self.value(&child, &mut icon.last_modified, unknown)?,
                _ => self.keep(child, unknown)?,
            }
        }
        Ok(icon)
    }

    pub(super) fn custom_data(&mut self, tag: &Tag<'a>, data: &mut CustomData) -> Result<()> {
        let before = data.items.len();
        self.keep_attributes(tag, &mut data.unknown)?;
        while let Some(child) = self.child(&mut data.unknown)? {
            if child.name == "Item" {
                let item = self.custom_data_item(&child)?;
                push(&mut data.items, item)?;
            } else {
                self.keep(child, &mut data.unknown)?;
            }
        }
        trim(&mut data.items, before);
        Ok(())
    }

    fn custom_data_item(&mut self, tag: &Tag<'a>) -> Result<CustomDataItem> {
        self.budget.charge(weight::ITEM)?;
        let mut item = CustomDataItem::default();
        let unknown = &mut item.unknown;
        self.keep_attributes(tag, unknown)?;
        while let Some(child) = self.child(unknown)? {
            match child.name {
                "Key" => self.value(&child, &mut item.key, unknown)?,
                "Value" => self.value(&child, &mut item.value, unknown)?,
                "LastModificationTime" => self.value(&child, &mut item.last_modified, unknown)?,
                _ => self.keep(child, unknown)?,
            }
        }
        Ok(item)
    }

    /// The identifier of an object. Without it, or with one that nobody can
    /// read, other objects and other devices cannot refer to the object.
    pub(super) fn uuid(
        &mut self,
        tag: &Tag<'a>,
        uuid: &mut Option<Uuid>,
        unknown: &mut Unknown,
    ) -> Result<()> {
        let mut value: Value<Uuid> = uuid.map(Value::Known).unwrap_or_default();
        self.value(tag, &mut value, unknown)?;
        *uuid = value.get();
        if uuid.is_none() {
            return Err(problem(DocumentProblem::Uuid));
        }
        Ok(())
    }
}
