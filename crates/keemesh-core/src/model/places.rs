//! Goes to every place of a database where content can be that this program
//! does not know.

use super::{CustomData, Database, EntryVersion, Times, Unknown};
use crate::error::Result;

type Change<'c> = dyn FnMut(&mut Unknown) -> Result<()> + 'c;

impl Database {
    /// Calls `change` for the unknown content of every object. The first error
    /// ends it.
    ///
    /// # Errors
    ///
    /// Those of `change`.
    pub(crate) fn change_unknown(&mut self, change: &mut Change<'_>) -> Result<()> {
        change(&mut self.unknown)?;
        change(&mut self.root_unknown)?;
        let meta = &mut self.meta;
        change(&mut meta.unknown)?;
        if let Some(settings) = &mut meta.memory_protection {
            change(&mut settings.unknown)?;
        }
        if let Some(icons) = &mut meta.custom_icons {
            change(&mut icons.unknown)?;
            for icon in &mut icons.icons {
                change(&mut icon.unknown)?;
            }
        }
        in_data(meta.custom_data.as_mut(), change)?;
        let mut open = vec![&mut self.root];
        while let Some(group) = open.pop() {
            change(&mut group.unknown)?;
            in_times(group.times.as_mut(), change)?;
            in_data(group.custom_data.as_mut(), change)?;
            for entry in &mut group.entries {
                in_version(&mut entry.current, change)?;
                if let Some(history) = &mut entry.history {
                    change(&mut history.unknown)?;
                    for version in &mut history.versions {
                        in_version(version, change)?;
                    }
                }
            }
            open.extend(&mut group.groups);
        }
        if let Some(deleted) = &mut self.deleted_objects {
            change(&mut deleted.unknown)?;
            for object in &mut deleted.objects {
                change(&mut object.unknown)?;
            }
        }
        Ok(())
    }
}

fn in_version(version: &mut EntryVersion, change: &mut Change<'_>) -> Result<()> {
    change(&mut version.unknown)?;
    in_times(version.times.as_mut(), change)?;
    for field in &mut version.fields {
        change(&mut field.unknown)?;
    }
    for file in &mut version.attachments {
        change(&mut file.unknown)?;
    }
    if let Some(auto_type) = &mut version.auto_type {
        change(&mut auto_type.unknown)?;
        for association in &mut auto_type.associations {
            change(&mut association.unknown)?;
        }
    }
    in_data(version.custom_data.as_mut(), change)
}

fn in_times(times: Option<&mut Times>, change: &mut Change<'_>) -> Result<()> {
    times.map_or(Ok(()), |times| change(&mut times.unknown))
}

fn in_data(data: Option<&mut CustomData>, change: &mut Change<'_>) -> Result<()> {
    let Some(data) = data else { return Ok(()) };
    change(&mut data.unknown)?;
    let mut items = data.items.iter_mut();
    items.try_for_each(|item| change(&mut item.unknown))
}
