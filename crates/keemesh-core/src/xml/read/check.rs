//! Looks at the database as a whole after it has been read.

use crate::{
    error::Result,
    memory::push,
    model::{CustomData, Database, Group, Uuid, Value},
    names::find_similar,
    secret::SharedText,
    xml::Remarks,
};

/// Counts what can only be seen when everything is there. Nothing is changed.
///
/// # Errors
///
/// [`crate::Error::OutOfMemory`].
pub(super) fn look_over(database: &Database, remarks: &mut Remarks) -> Result<()> {
    let icons = database.meta.custom_icons.iter().flat_map(|all| &all.icons);
    let mut icon_ids: Vec<Uuid> = Vec::new();
    for icon in icons {
        let uuid = icon.uuid.filter(|uuid| !uuid.is_zero());
        if uuid.is_none() || icon.data.is_absent() {
            add(&mut remarks.incomplete_items, 1);
        }
        if let Some(uuid) = uuid {
            push(&mut icon_ids, uuid)?;
        }
    }
    icon_ids.sort_unstable();

    let mut look = Look {
        icon_ids: &icon_ids,
        remarks,
        names: Vec::new(),
    };
    look.custom_data(database.meta.custom_data.as_ref())?;
    let mut ids: Vec<Uuid> = Vec::new();
    for group in database.groups() {
        push(&mut ids, group.uuid)?;
        for entry in &group.entries {
            push(&mut ids, entry.uuid())?;
        }
        look.group(group)?;
    }
    ids.sort_unstable();
    let repeated = repeated(&ids).saturating_add(repeated(&icon_ids));
    add(&mut remarks.repeated_uuids, repeated);
    Ok(())
}

fn add(number: &mut u64, more: usize) {
    *number = number.saturating_add(u64::try_from(more).unwrap_or(u64::MAX));
}

/// Number of elements of a sorted list that are equal to the one before.
fn repeated<T: PartialEq>(sorted: &[T]) -> usize {
    let pairs = sorted.iter().zip(sorted.iter().skip(1));
    pairs.filter(|(left, right)| left == right).count()
}

struct Look<'a, 'b> {
    /// Sorted.
    icon_ids: &'b [Uuid],
    remarks: &'b mut Remarks,
    /// Used again for every list, so that it does not need new memory.
    names: Vec<&'a str>,
}

impl<'a> Look<'a, '_> {
    fn group(&mut self, group: &'a Group) -> Result<()> {
        self.icon(&group.custom_icon);
        self.custom_data(group.custom_data.as_ref())?;
        for version in group.entries.iter().flat_map(|entry| entry.versions()) {
            self.icon(&version.custom_icon);
            self.names(version.fields.iter().map(|field| &field.name))?;
            self.names(version.attachments.iter().map(|file| &file.name))?;
            self.custom_data(version.custom_data.as_ref())?;
            let associations = version.auto_type.iter().flat_map(|a| &a.associations);
            let incomplete = associations
                .filter(|association| {
                    association.window.is_none() || association.sequence.is_none()
                })
                .count();
            add(&mut self.remarks.incomplete_items, incomplete);
        }
        Ok(())
    }

    fn icon(&mut self, reference: &Value<Uuid>) {
        let wanted = reference.get().filter(|uuid| !uuid.is_zero());
        if wanted.is_some_and(|uuid| self.icon_ids.binary_search(&uuid).is_err()) {
            add(&mut self.remarks.missing_icons, 1);
        }
    }

    fn custom_data(&mut self, data: Option<&'a CustomData>) -> Result<()> {
        let Some(data) = data else { return Ok(()) };
        self.names(data.items.iter().filter_map(|item| item.key.as_ref()))?;
        let incomplete = data
            .items
            .iter()
            .filter(|item| item.key.is_none() || item.value.is_none())
            .count();
        add(&mut self.remarks.incomplete_items, incomplete);
        Ok(())
    }

    fn names(&mut self, names: impl Iterator<Item = &'a SharedText>) -> Result<()> {
        self.names.clear();
        for name in names {
            push(&mut self.names, name.expose())?;
        }
        self.names.sort_unstable();
        add(&mut self.remarks.repeated_names, repeated(&self.names));
        self.names.dedup();
        let (mut last, mut similar) = (None, 0);
        find_similar(&self.names, |name, _| {
            if last.replace(name) != Some(name) {
                similar += 1;
            }
        })?;
        add(&mut self.remarks.similar_names, similar);
        Ok(())
    }
}
