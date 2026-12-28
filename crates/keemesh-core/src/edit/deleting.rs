//! Deleting: into the recycle bin and for good.

use super::{
    clock::after,
    entered::check_text,
    groups::{GroupProperties, new_group},
    moving::relocate,
    place::{
        Object, check_entry_fits, check_group_fits, depth_of, entry_at, find, find_group, group_at,
        group_at_mut, problem,
    },
    records::Records,
};
use crate::{
    error::{EditProblem, Error, Result},
    memory::{out_of_memory, push},
    model::{Database, Entry, Group, Inheritable, Time, Uuid},
    secret::SharedText,
};

/// The icon with the waste bin.
const WASTE_BIN: u32 = 43;

/// What [`delete`] has done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use = "the object may still be there"]
pub enum Deletion {
    /// The object is in the recycle bin now.
    Recycled,
    /// Nothing has happened: the object would be gone for good. If the user
    /// agrees, [`delete_permanently`] does it.
    WouldBePermanent(PermanentReason),
}

/// Why an object cannot go to the recycle bin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PermanentReason {
    /// The recycle bin is switched off.
    RecycleBinOff,
    /// The object is in the recycle bin already.
    InRecycleBin,
    /// The object is the recycle bin.
    IsRecycleBin,
    /// The recycle bin is in the group.
    ContainsRecycleBin,
    /// The groups in the object are nested so deeply that one more level
    /// above them is not possible.
    TooDeep,
}

/// The group that is the recycle bin.
///
/// `None` if there is none yet: the database names no group, one that does not
/// exist, or the topmost one, which cannot be the recycle bin. Whether the
/// recycle bin is switched on is another question, see
/// [`crate::model::Meta::is_recycle_bin_enabled`].
#[must_use]
pub fn recycle_bin(database: &Database) -> Option<&Group> {
    let uuid = database.meta.recycle_bin()?;
    database.groups().skip(1).find(|group| group.uuid == uuid)
}

/// The way to the recycle bin, or `None` if there is none yet.
fn way_to_recycle_bin(database: &Database) -> Result<Option<Vec<usize>>> {
    let Some(uuid) = recycle_bin(database).map(|bin| bin.uuid) else {
        return Ok(None);
    };
    find_group(database, uuid).map(Some)
}

/// Deletes a group or an entry: it is moved to the recycle bin.
///
/// This is a move like any other, see [`super::move_to`]. If there is no
/// recycle bin yet, a group with the name `recycle_bin_name` is created for it
/// in the topmost group, as the original does it: with the icon of a waste
/// bin, collapsed, and with auto-type and searching switched off. Unlike the
/// original this also sets the time for the choice of the recycle bin. By that
/// time a merge decides which of two new recycle bins is used (SYNC-20).
///
/// Nothing is deleted for good. If the object cannot go to the recycle bin,
/// the answer says why, and nothing has changed.
///
/// # Errors
///
/// * [`EditProblem::UnknownObject`] and [`EditProblem::RepeatedIdentifier`]
///   for the object and for the recycle bin,
/// * [`EditProblem::TopmostGroup`] for the topmost group,
/// * [`EditProblem::Characters`] if the name for the recycle bin has
///   characters that the format cannot hold,
/// * [`Error::NoRandomNumbers`] and [`Error::OutOfMemory`].
pub fn delete(
    database: &mut Database,
    object: Uuid,
    recycle_bin_name: &str,
    now: Time,
) -> Result<Deletion> {
    let object = find(database, object)?;
    if object == Object::Topmost {
        return Err(problem(EditProblem::TopmostGroup));
    }
    if !database.meta.is_recycle_bin_enabled() {
        return Ok(Deletion::WouldBePermanent(PermanentReason::RecycleBinOff));
    }
    let bin = way_to_recycle_bin(database)?;
    if let Some(reason) = why_not_into(bin.as_deref(), &object) {
        return Ok(Deletion::WouldBePermanent(reason));
    }
    // A new recycle bin is below the topmost group.
    let depth = bin.as_ref().map_or(2, |bin| depth_of(bin));
    let fits = match &object {
        Object::Topmost => Ok(()),
        Object::Group(place) => check_group_fits(
            group_at(&database.root, &place.way())?,
            depth.saturating_add(1),
            Some(depth_of(&place.way())),
        ),
        Object::Entry(place) => check_entry_fits(entry_at(&database.root, place)?, depth),
    };
    match fits {
        Err(Error::LimitExceeded { .. }) => {
            return Ok(Deletion::WouldBePermanent(PermanentReason::TooDeep));
        }
        other => other?,
    }
    let bin = match bin {
        Some(bin) => bin,
        None => create_recycle_bin(database, recycle_bin_name, now)?,
    };
    match object {
        Object::Topmost => return Err(problem(EditProblem::TopmostGroup)),
        Object::Group(place) => relocate::<Group>(database, &place, &bin, None, now)?,
        Object::Entry(place) => relocate::<Entry>(database, &place, &bin, None, now)?,
    };
    Ok(Deletion::Recycled)
}

/// Why an object cannot be moved into the recycle bin, looking only at where
/// both are.
fn why_not_into(bin: Option<&[usize]>, object: &Object) -> Option<PermanentReason> {
    let bin = bin?;
    let (parent, own) = match object {
        Object::Topmost => return None,
        Object::Group(place) => (&place.parent, Some(place.way())),
        Object::Entry(place) => (&place.parent, None),
    };
    if parent.starts_with(bin) {
        Some(PermanentReason::InRecycleBin)
    } else if own.as_deref() == Some(bin) {
        Some(PermanentReason::IsRecycleBin)
    } else if own.is_some_and(|own| bin.starts_with(&own)) {
        Some(PermanentReason::ContainsRecycleBin)
    } else {
        None
    }
}

/// Creates the recycle bin and returns the way to it. There is room in it for
/// one object, so that moving that object cannot fail any more.
fn create_recycle_bin(database: &mut Database, name: &str, now: Time) -> Result<Vec<usize>> {
    check_text(name)?;
    let properties = GroupProperties {
        name: SharedText::copy_of(name)?,
        icon: WASTE_BIN,
        auto_type_enabled: Inheritable::No,
        searching_enabled: Inheritable::No,
        ..GroupProperties::default()
    };
    let mut bin = new_group(&properties, now)?;
    bin.expanded = false.into();
    bin.groups.try_reserve(1).map_err(out_of_memory)?;
    bin.entries.try_reserve(1).map_err(out_of_memory)?;
    let uuid = bin.uuid;
    let index = database.root.groups.len();
    push(&mut database.root.groups, bin)?;
    let changed = &mut database.meta.recycle_bin_changed;
    *changed = after(now, changed).into();
    database.meta.recycle_bin = uuid.into();
    Ok(vec![index])
}

/// Deletes a group or an entry for good, with everything in it.
///
/// Every group and every entry that is gone leaves a record in the list of
/// deleted objects. Its time is `now`, or a second after the last change or
/// the last move of that object if the clock is behind that, so that the next
/// merge deletes it everywhere (SYNC-18).
///
/// Whatever refers to the object still does so: the settings of the database
/// (recycle bin, templates, the group that was selected last), the previous
/// group of other objects and the entry at the top of a list. Every program
/// takes a reference that leads nowhere for none. Removing it would be a
/// change of its own that wins against another device in a merge, although the
/// group is still there if somebody has put something into it in the meantime
/// (SYNC-18a).
///
/// # Errors
///
/// * [`EditProblem::UnknownObject`],
/// * [`EditProblem::RepeatedIdentifier`] if another object has the identifier
///   of the object or of something in it. A merge would delete that one too.
/// * [`EditProblem::TopmostGroup`] for the topmost group,
/// * [`Error::OutOfMemory`].
pub fn delete_permanently(database: &mut Database, object: Uuid, now: Time) -> Result<()> {
    let object = find(database, object)?;
    let mut records = Records::new();
    match object {
        Object::Topmost => return Err(problem(EditProblem::TopmostGroup)),
        Object::Group(place) => {
            records.add_group(group_at(&database.root, &place.way())?, now)?;
            records.write(database)?;
            let parent = group_at_mut(&mut database.root, &place.parent)?;
            parent.groups.remove(place.index);
        }
        Object::Entry(place) => {
            records.add_entry(entry_at(&database.root, &place)?, now)?;
            records.write(database)?;
            let parent = group_at_mut(&mut database.root, &place.parent)?;
            parent.entries.remove(place.index);
        }
    }
    Ok(())
}

/// Deletes everything in the recycle bin for good, as [`delete_permanently`]
/// does it. The recycle bin itself stays. Returns how many groups and entries
/// are gone; without a recycle bin that is none.
///
/// # Errors
///
/// * [`EditProblem::RepeatedIdentifier`] if another object has the identifier
///   of the recycle bin or of something in it,
/// * [`Error::OutOfMemory`].
pub fn empty_recycle_bin(database: &mut Database, now: Time) -> Result<usize> {
    let Some(way) = way_to_recycle_bin(database)? else {
        return Ok(0);
    };
    let bin = group_at(&database.root, &way)?;
    let mut records = Records::new();
    for group in &bin.groups {
        records.add_group(group, now)?;
    }
    for entry in &bin.entries {
        records.add_entry(entry, now)?;
    }
    let count = records.len();
    records.write(database)?;
    let bin = group_at_mut(&mut database.root, &way)?;
    bin.groups.clear();
    bin.entries.clear();
    Ok(count)
}
