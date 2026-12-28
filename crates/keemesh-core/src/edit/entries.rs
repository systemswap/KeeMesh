//! New entries, changes to entries, and the versions in their history.

use super::{
    clock::{new_times, note_change},
    content::is_same_content,
    entered::check_version,
    history::{HistoryLimits, last_modified},
    icons::drop_missing_icon,
    place::{
        Place, check_entry_fits, check_versions_fit, depth_of, entry_at, entry_at_mut, find_entry,
        find_group, group_at_mut, is_known, problem,
    },
};
use crate::{
    error::{EditProblem, Result},
    memory::{out_of_memory, push},
    model::{
        AutoType, Colour, Database, Entry, EntryVersion, Field, History, Meta, Time, Times, Uuid,
        Value, field_name,
    },
    secret::SharedText,
    xml::forget_absent_values,
};

/// An entry for an editor to begin with. The database stays as it is until
/// the finished entry is handed to [`add_entry`] (UI-12, TEST-26).
///
/// The entry has the five standard fields, protected as the settings of the
/// database say, and the user name for new entries. Everything else that the
/// original always writes is there and empty.
///
/// # Errors
///
/// [`crate::Error::NoRandomNumbers`] if there is no identifier for it.
pub fn new_entry(database: &Database) -> Result<EntryVersion> {
    let mut version = EntryVersion::with_uuid(Uuid::new_random()?);
    version.icon = 0.into();
    version.foreground = Some(Colour::default());
    version.background = Some(Colour::default());
    version.override_url = Some(SharedText::new());
    version.tags = Some(SharedText::new());
    version.auto_type = Some(AutoType {
        enabled: true.into(),
        obfuscation: 0.into(),
        ..AutoType::default()
    });
    add_standard_fields(&mut version, &database.meta);
    if let Some(name) = &database.meta.default_user_name {
        version.set_field(field_name::USER_NAME, name.clone(), false);
    }
    Ok(version)
}

/// Adds an entry at the end of a group and returns its identifier.
///
/// `version` is the content, usually one from [`new_entry`]. Missing standard
/// fields are added, and standard fields are marked as protected if the
/// settings of the database ask for it. Of the times only the expiry is taken
/// from the content; all others are `now`, and the entry has not been used
/// yet.
///
/// The identifier is that of the content. The one of zeros is replaced by a
/// new one. A reference to a custom icon that the database does not have is
/// left out.
///
/// # Errors
///
/// * [`EditProblem::UnknownObject`] and [`EditProblem::RepeatedIdentifier`]
///   for the group,
/// * [`EditProblem::IdentifierInUse`] if there is or was an object with the
///   identifier of the content,
/// * [`EditProblem::Characters`], [`EditProblem::RepeatedName`] and
///   [`EditProblem::SimilarName`] for the content, see [`change_entry`],
/// * [`crate::Error::LimitExceeded`] if unknown content in it is nested too
///   deeply for this group,
/// * [`crate::Error::NoRandomNumbers`] and [`crate::Error::OutOfMemory`].
pub fn add_entry(
    database: &mut Database,
    group: Uuid,
    mut version: EntryVersion,
    now: Time,
) -> Result<Uuid> {
    let way = find_group(database, group)?;
    if version.uuid.is_zero() {
        version.uuid = Uuid::new_random()?;
    }
    if is_known(database, version.uuid) {
        return Err(problem(EditProblem::IdentifierInUse));
    }
    let new = field_name::STANDARD.len();
    version.fields.try_reserve(new).map_err(out_of_memory)?;
    drop_missing_icon(&database.meta, &mut version.custom_icon, None);
    add_standard_fields(&mut version, &database.meta);
    check_version(&version, None)?;
    let times = version.times.take().unwrap_or_default();
    version.times = Some(new_times_with(now, times));
    version.previous_parent = Value::Absent;
    forget_inner_history(&mut version)?;
    forget_absent_values(&mut version);
    let uuid = version.uuid;
    let entry = Entry {
        current: version,
        history: Some(History::default()),
    };
    check_entry_fits(&entry, depth_of(&way))?;
    push(&mut group_at_mut(&mut database.root, &way)?.entries, entry)?;
    Ok(uuid)
}

/// The times of a new object with the expiry that the caller has chosen.
fn new_times_with(now: Time, chosen: Times) -> Times {
    let new = new_times(now);
    let or_new = |chosen: Value<Time>, new| if chosen.is_absent() { new } else { chosen };
    Times {
        expiry: or_new(chosen.expiry, new.expiry),
        expires: chosen.expires.get_or(false).into(),
        unknown: chosen.unknown,
        ..new
    }
}

/// Adds the standard fields that are missing, and marks those that the
/// database wants to be protected.
fn add_standard_fields(version: &mut EntryVersion, meta: &Meta) {
    for name in field_name::STANDARD {
        if version.field(name).is_none() {
            version.set_field(name, SharedText::new(), false);
        }
    }
    let standard = |field: &&mut Field| meta.protects(field.name.expose());
    for field in version.fields.iter_mut().filter(standard) {
        field.protected = true;
    }
}

/// Replaces the content of an entry by a new one. Returns whether there was
/// anything to change.
///
/// `version` is the complete new content: usually a
/// [`copy`](EntryVersion::copy) of the current version with the changes in it,
/// so that everything the caller does not know is still there. The core
/// compares both, see [`is_same_content`]. If nothing differs, nothing happens
/// at all: no earlier version, no new time, no use (KDBX-10, TEST-26).
///
/// Otherwise the version before goes to the end of the history, and the
/// history is shortened to the limits of the database (KDBX-11). The version
/// before stays whatever its size, unless the limits allow no history at all.
/// The entry was changed and used `now`, or a second after its last change if
/// the clock is behind that. The groups above it stay as they are.
///
/// The identifier, the previous group and all times but the expiry are those
/// of the entry, whatever `version` says. A reference to a custom icon that
/// the database does not have is left out, for example because the icon was
/// deleted while the user was editing. Only one that the entry has already
/// stays.
///
/// # Errors
///
/// * [`EditProblem::UnknownObject`] and [`EditProblem::RepeatedIdentifier`],
/// * [`EditProblem::Characters`] if a new text that is not the value of a
///   field has characters that the format cannot hold. [`crate::xml::can_hold`]
///   finds them; the user should know before the change is confirmed. A text
///   from a file that was encrypted there can have them, but only at its own
///   place.
/// * [`EditProblem::RepeatedName`] if two fields, two attachments or two items
///   of custom data have the same new name. Other programs refuse such a file.
///   The new name of an attachment is also refused if the original takes it
///   for that of another one ([`crate::names`]): it would lose one of them.
/// * [`EditProblem::SimilarName`] if the original takes the new name of a field
///   or of an item of custom data for that of another one.
/// * [`crate::Error::LimitExceeded`] if unknown content is nested so deeply
///   that it does not fit into the history,
/// * [`crate::Error::OutOfMemory`].
pub fn change_entry(
    database: &mut Database,
    entry: Uuid,
    version: EntryVersion,
    now: Time,
) -> Result<bool> {
    let place = find_entry(database, entry)?;
    let current = &entry_at(&database.root, &place)?.current;
    check_version(&version, Some(current))?;
    replace(database, &place, version, now)
}

/// Makes an earlier version the current one again. Returns whether there was
/// anything to change.
///
/// `index` is the number of the version in [`Entry::earlier_versions`]. This
/// is a change like any other, see [`change_entry`]: the state before it goes
/// to the end of the history. The earlier version stays where it is, unless
/// the limits of the history remove it.
///
/// # Errors
///
/// * [`EditProblem::UnknownObject`] and [`EditProblem::RepeatedIdentifier`],
/// * [`EditProblem::UnknownVersion`] if there is no version with this number,
/// * [`crate::Error::LimitExceeded`] and [`crate::Error::OutOfMemory`] as for
///   [`change_entry`].
pub fn restore_version(
    database: &mut Database,
    entry: Uuid,
    index: usize,
    now: Time,
) -> Result<bool> {
    let place = find_entry(database, entry)?;
    let earlier = entry_at(&database.root, &place)?.earlier_versions();
    let version = earlier.get(index);
    let version = version
        .ok_or(problem(EditProblem::UnknownVersion))?
        .copy()?;
    replace(database, &place, version, now)
}

/// Gives the entry at a place a new content, see [`change_entry`].
pub(super) fn replace(
    database: &mut Database,
    place: &Place,
    mut version: EntryVersion,
    now: Time,
) -> Result<bool> {
    let limits = HistoryLimits::of(&database.meta);
    let before = &entry_at(&database.root, place)?.current;
    let icon = before.custom_icon();
    drop_missing_icon(&database.meta, &mut version.custom_icon, icon);
    take_over_identity(&mut version, before);
    forget_inner_history(&mut version)?;
    forget_absent_values(&mut version);
    if is_same_content(before, &version)? {
        return Ok(false);
    }
    check_versions_fit(&version, before, depth_of(&place.parent))?;

    let entry = entry_at_mut(&mut database.root, place)?;
    if let Some(history) = &mut entry.history {
        history.versions.try_reserve(1).map_err(out_of_memory)?;
    }
    note_change(version.times.get_or_insert_default(), now);
    let before = core::mem::replace(&mut entry.current, version);
    let history = entry.history.get_or_insert_default();
    history.versions.push(before);
    limits.apply_to_change(history);
    Ok(true)
}

/// Removes a history from an earlier version that becomes the current one.
///
/// Inside an earlier version a history means nothing. Some file may have one
/// there all the same, and it is kept as unknown content. In the current version
/// the same element is the history of the entry: the next file would have two of
/// them, the reader would put them together, and the proof of every save would
/// fail. The earlier version stays in the history as it is, so nothing is lost.
fn forget_inner_history(version: &mut EntryVersion) -> Result<()> {
    version.unknown.remove_elements("History")
}

/// Gives a new version what it cannot change itself.
fn take_over_identity(version: &mut EntryVersion, before: &EntryVersion) {
    version.uuid = before.uuid;
    version.previous_parent = before.previous_parent.clone();
    let new = version.times.take().unwrap_or_default();
    version.times = Some(Times {
        expiry: new.expiry,
        expires: new.expires,
        unknown: new.unknown,
        ..before.times.as_ref().map(Times::known).unwrap_or_default()
    });
}

/// Removes earlier versions of an entry: all that `is_unwanted` accepts. They
/// are gone for good.
///
/// If there was none, nothing happens. Otherwise the history is shortened to
/// the limits of the database as well (KDBX-11), and the entry was changed
/// `now`, as in the original. Its content is the same and no version is added.
///
/// Returns how many versions are gone, with those that the limits have
/// removed.
///
/// # Errors
///
/// [`EditProblem::UnknownObject`] and [`EditProblem::RepeatedIdentifier`].
pub fn remove_versions(
    database: &mut Database,
    entry: Uuid,
    is_unwanted: impl Fn(&EntryVersion) -> bool,
    now: Time,
) -> Result<usize> {
    let place = find_entry(database, entry)?;
    let limits = HistoryLimits::of(&database.meta);
    let entry = entry_at_mut(&mut database.root, &place)?;
    let newest = last_modified(&entry.current);
    let Some(history) = &mut entry.history else {
        return Ok(0);
    };
    let before = history.versions.len();
    history.versions.retain(|version| !is_unwanted(version));
    let removed = before.saturating_sub(history.versions.len());
    if removed == 0 {
        return Ok(0);
    }
    let removed = removed.saturating_add(limits.apply(history, newest));
    note_change(entry.current.times.get_or_insert_default(), now);
    Ok(removed)
}
