//! Writes what a database says about itself.

use super::Writer;
use crate::{
    error::Result,
    model::{Colour, CustomData, CustomIcons, MemoryProtection, Meta},
    xml::weight,
};

/// The name of this program, which the format wants to know.
const GENERATOR: &str = "KeeMesh";

impl<'d> Writer<'d> {
    pub(super) fn meta(&mut self, meta: &'d Meta) -> Result<()> {
        let unknown = &meta.unknown;
        self.open("Meta", unknown)?;
        self.leaf("Generator", GENERATOR, unknown)?;
        self.value("SettingsChanged", &meta.settings_changed, unknown)?;
        self.text("DatabaseName", meta.name.as_ref(), unknown)?;
        self.value("DatabaseNameChanged", &meta.name_changed, unknown)?;
        self.text("DatabaseDescription", meta.description.as_ref(), unknown)?;
        self.value(
            "DatabaseDescriptionChanged",
            &meta.description_changed,
            unknown,
        )?;
        self.text("DefaultUserName", meta.default_user_name.as_ref(), unknown)?;
        self.value(
            "DefaultUserNameChanged",
            &meta.default_user_name_changed,
            unknown,
        )?;
        self.value(
            "MaintenanceHistoryDays",
            &meta.maintenance_history_days,
            unknown,
        )?;
        self.text("Color", meta.colour.as_ref().map(Colour::text), unknown)?;
        self.value("MasterKeyChanged", &meta.master_key_changed, unknown)?;
        self.value(
            "MasterKeyChangeRec",
            &meta.master_key_change_recommended,
            unknown,
        )?;
        self.value(
            "MasterKeyChangeForce",
            &meta.master_key_change_forced,
            unknown,
        )?;
        self.value(
            "MasterKeyChangeForceOnce",
            &meta.master_key_change_forced_once,
            unknown,
        )?;
        if let Some(settings) = &meta.memory_protection {
            self.memory_protection(settings)?;
        }
        if let Some(icons) = &meta.custom_icons {
            self.custom_icons(icons)?;
        }
        self.value("RecycleBinEnabled", &meta.recycle_bin_enabled, unknown)?;
        self.value("RecycleBinUUID", &meta.recycle_bin, unknown)?;
        self.value("RecycleBinChanged", &meta.recycle_bin_changed, unknown)?;
        self.value("EntryTemplatesGroup", &meta.entry_templates_group, unknown)?;
        self.value(
            "EntryTemplatesGroupChanged",
            &meta.entry_templates_group_changed,
            unknown,
        )?;
        self.value("HistoryMaxItems", &meta.history_max_items, unknown)?;
        self.value("HistoryMaxSize", &meta.history_max_size, unknown)?;
        self.value("LastSelectedGroup", &meta.last_selected_group, unknown)?;
        self.value("LastTopVisibleGroup", &meta.last_top_visible_group, unknown)?;
        self.custom_data(meta.custom_data.as_ref())?;
        self.close("Meta", unknown)
    }

    fn memory_protection(&mut self, settings: &'d MemoryProtection) -> Result<()> {
        let unknown = &settings.unknown;
        self.open("MemoryProtection", unknown)?;
        self.value("ProtectTitle", &settings.title, unknown)?;
        self.value("ProtectUserName", &settings.user_name, unknown)?;
        self.value("ProtectPassword", &settings.password, unknown)?;
        self.value("ProtectURL", &settings.url, unknown)?;
        self.value("ProtectNotes", &settings.notes, unknown)?;
        self.close("MemoryProtection", unknown)
    }

    fn custom_icons(&mut self, icons: &'d CustomIcons) -> Result<()> {
        self.open("CustomIcons", &icons.unknown)?;
        for icon in &icons.icons {
            self.budget.charge(weight::ICON)?;
            let unknown = &icon.unknown;
            self.open("Icon", unknown)?;
            if let Some(uuid) = icon.uuid {
                self.value("UUID", &uuid.into(), unknown)?;
            }
            self.value("Data", &icon.data, unknown)?;
            self.text("Name", icon.name.as_ref(), unknown)?;
            self.value("LastModificationTime", &icon.last_modified, unknown)?;
            self.close("Icon", unknown)?;
        }
        self.close("CustomIcons", &icons.unknown)
    }

    pub(super) fn custom_data(&mut self, data: Option<&'d CustomData>) -> Result<()> {
        let Some(data) = data else { return Ok(()) };
        self.open("CustomData", &data.unknown)?;
        for item in &data.items {
            self.budget.charge(weight::ITEM)?;
            let unknown = &item.unknown;
            self.open("Item", unknown)?;
            self.text("Key", item.key.as_ref(), unknown)?;
            self.text("Value", item.value.as_ref(), unknown)?;
            self.value("LastModificationTime", &item.last_modified, unknown)?;
            self.close("Item", unknown)?;
        }
        self.close("CustomData", &data.unknown)
    }
}
