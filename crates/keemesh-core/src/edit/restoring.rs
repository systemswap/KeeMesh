//! Taking back a single part of an earlier version (UI-54).

use super::{
    content::EntryPart,
    entered::check_version,
    entries::replace,
    place::{entry_at, find_entry, problem},
};
use crate::{
    error::{EditProblem, Result},
    model::{AttachedFile, Database, EntryVersion, Field, Time, Uuid},
};

/// Gives an entry one part of an earlier version again, for example only its
/// password. Returns whether there was anything to change.
///
/// `index` is the number of the version in
/// [`Entry::earlier_versions`](crate::model::Entry::earlier_versions) and
/// `part` usually one of the [`super::differences`]. Everything else stays as it is.
/// If the earlier version does not have the field or the attachment, the entry
/// does not have it afterwards either.
///
/// This is a change like any other, see [`super::change_entry`]: the state
/// before it goes into the history, so it can be undone in the same way. After
/// a merge the change of another device is in the history if this device has
/// changed the entry later; this brings it back without losing the own one
/// (SYNC-21a).
///
/// # Errors
///
/// * [`EditProblem::UnknownObject`] and [`EditProblem::RepeatedIdentifier`],
/// * [`EditProblem::UnknownVersion`] if there is no version with this number,
/// * [`EditProblem::Characters`] and [`EditProblem::RepeatedName`] if the part
///   has something that only a file of another program can have and that the
///   current version could not keep. [`super::restore_version`] can still
///   bring back the whole version.
/// * [`crate::Error::LimitExceeded`] and [`crate::Error::OutOfMemory`] as for
///   [`super::change_entry`].
pub fn restore_part(
    database: &mut Database,
    entry: Uuid,
    index: usize,
    part: &EntryPart,
    now: Time,
) -> Result<bool> {
    let place = find_entry(database, entry)?;
    let entry = entry_at(&database.root, &place)?;
    let earlier = entry.earlier_versions().get(index);
    let earlier = earlier.ok_or(problem(EditProblem::UnknownVersion))?;
    let mut version = entry.current.clone();
    part.copy(earlier, &mut version);
    check_version(&version, Some(&entry.current))?;
    replace(database, &place, version, now)
}

impl EntryPart {
    /// Gives `to` this part of another version.
    fn copy(&self, from: &EntryVersion, to: &mut EntryVersion) {
        match self {
            Self::Field(name) => {
                replace_named(&mut to.fields, &from.fields, |field: &Field| {
                    field.name == *name
                });
            }
            Self::Attachment(name) => {
                let is_meant = |file: &AttachedFile| file.name == *name;
                replace_named(&mut to.attachments, &from.attachments, is_meant);
            }
            Self::Tags => to.tags.clone_from(&from.tags),
            Self::Icon => {
                to.icon.clone_from(&from.icon);
                to.custom_icon.clone_from(&from.custom_icon);
            }
            Self::Foreground => to.foreground.clone_from(&from.foreground),
            Self::Background => to.background.clone_from(&from.background),
            Self::OverrideUrl => to.override_url.clone_from(&from.override_url),
            Self::QualityCheck => to.quality_check.clone_from(&from.quality_check),
            Self::Expiry => {
                let from = from.times.clone().unwrap_or_default();
                let to = to.times.get_or_insert_default();
                to.expiry = from.expiry;
                to.expires = from.expires;
            }
            Self::AutoType => to.auto_type.clone_from(&from.auto_type),
            Self::CustomData => to.custom_data.clone_from(&from.custom_data),
            Self::Unknown => {
                to.unknown.clone_from(&from.unknown);
                let from = from.times.clone().unwrap_or_default();
                to.times.get_or_insert_default().unknown = from.unknown;
            }
        }
    }
}

/// Replaces the members of a list that are meant by those of another one. They
/// come to the place of the first one, or to the end if there was none.
fn replace_named<T: Clone>(list: &mut Vec<T>, other: &[T], is_meant: impl Fn(&T) -> bool) {
    let place = list.iter().position(&is_meant).unwrap_or(list.len());
    list.retain(|member| !is_meant(member));
    let new = other.iter().filter(|member| is_meant(member)).cloned();
    list.splice(place..place, new);
}
