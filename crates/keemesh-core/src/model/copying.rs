//! A copy of a whole database (KDBX-07).
//!
//! [`Clone::clone`] ends the program if there is no memory, and with it every
//! change that is not saved yet. A file can have millions of small objects, so
//! what works on a copy of a database takes this one. It shares all texts,
//! attachments and icons with the original.

use core::{mem, slice};

use super::{
    CustomData, CustomIcon, CustomIcons, Database, DeletedObject, DeletedObjects, Entry, Group,
    MemoryProtection, Meta,
};
use crate::{
    error::Result,
    memory::{copy_each, out_of_memory, push},
};

impl Database {
    /// A copy that reports a lack of memory, unlike [`Clone::clone`]. It shares
    /// all texts, attachments and icons with the original.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub fn copy(&self) -> Result<Self> {
        let deleted_objects = self.deleted_objects.as_ref();
        Ok(Self {
            meta: self.meta.copy()?,
            root: self.root.copy()?,
            deleted_objects: deleted_objects.map(DeletedObjects::copy).transpose()?,
            root_unknown: self.root_unknown.copy()?,
            unknown: self.unknown.copy()?,
        })
    }
}

impl DeletedObjects {
    fn copy(&self) -> Result<Self> {
        Ok(Self {
            objects: copy_each(&self.objects, DeletedObject::copy)?,
            unknown: self.unknown.copy()?,
        })
    }
}

impl CustomIcons {
    fn copy(&self) -> Result<Self> {
        Ok(Self {
            icons: copy_each(&self.icons, CustomIcon::copy)?,
            unknown: self.unknown.copy()?,
        })
    }
}

impl Meta {
    fn copy(&self) -> Result<Self> {
        let memory_protection = self.memory_protection.as_ref();
        let custom_icons = self.custom_icons.as_ref();
        let custom_data = self.custom_data.as_ref();
        Ok(Self {
            generator: self.generator.clone(),
            settings_changed: self.settings_changed.clone(),
            name: self.name.clone(),
            name_changed: self.name_changed.clone(),
            description: self.description.clone(),
            description_changed: self.description_changed.clone(),
            default_user_name: self.default_user_name.clone(),
            default_user_name_changed: self.default_user_name_changed.clone(),
            maintenance_history_days: self.maintenance_history_days.clone(),
            colour: self.colour.clone(),
            master_key_changed: self.master_key_changed.clone(),
            master_key_change_recommended: self.master_key_change_recommended.clone(),
            master_key_change_forced: self.master_key_change_forced.clone(),
            master_key_change_forced_once: self.master_key_change_forced_once.clone(),
            memory_protection: memory_protection.map(MemoryProtection::copy).transpose()?,
            custom_icons: custom_icons.map(CustomIcons::copy).transpose()?,
            recycle_bin_enabled: self.recycle_bin_enabled.clone(),
            recycle_bin: self.recycle_bin.clone(),
            recycle_bin_changed: self.recycle_bin_changed.clone(),
            entry_templates_group: self.entry_templates_group.clone(),
            entry_templates_group_changed: self.entry_templates_group_changed.clone(),
            history_max_items: self.history_max_items.clone(),
            history_max_size: self.history_max_size.clone(),
            last_selected_group: self.last_selected_group.clone(),
            last_top_visible_group: self.last_top_visible_group.clone(),
            custom_data: custom_data.map(CustomData::copy).transpose()?,
            unknown: self.unknown.copy()?,
        })
    }
}

/// A group whose copy still lacks some of the groups in it.
struct Open<'g> {
    copy: Group,
    missing: slice::Iter<'g, Group>,
}

impl<'g> Open<'g> {
    fn new(group: &'g Group) -> Result<Self> {
        let mut copy = group.copy_alone()?;
        copy.entries = copy_each(&group.entries, Entry::copy_to_keep)?;
        let count = group.groups.len();
        copy.groups
            .try_reserve_exact(count)
            .map_err(out_of_memory)?;
        let missing = group.groups.iter();
        Ok(Self { copy, missing })
    }
}

impl Group {
    /// A copy with everything in it. The groups can lie in each other as deeply
    /// as a file says, so this keeps its own list of those that are open.
    fn copy(&self) -> Result<Self> {
        let mut current = Open::new(self)?;
        let mut around = Vec::new();
        loop {
            if let Some(inner) = current.missing.next() {
                let inner = Open::new(inner)?;
                push(&mut around, mem::replace(&mut current, inner))?;
            } else if let Some(outer) = around.pop() {
                let done = mem::replace(&mut current, outer);
                // There is room for it already.
                current.copy.groups.push(done.copy);
            } else {
                return Ok(current.copy);
            }
        }
    }
}
