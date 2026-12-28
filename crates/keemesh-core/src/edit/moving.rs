//! Another place for a group or an entry.

use super::{
    clock::note_move,
    place::{
        Object, Place, Way, check_entry_fits, check_group_fits, depth_of, find, find_group,
        group_at, group_at_mut, problem,
    },
};
use crate::{
    error::{EditProblem, Result},
    memory::out_of_memory,
    model::{Database, Entry, Group, Time, Times, Uuid, Value},
};

/// Moves a group or an entry to another group, or to another place in the
/// group in which it is. Returns whether it was somewhere else before.
///
/// `position` is the number that the object will have among the groups or the
/// entries there. A number beyond the end means the end. Without a number the
/// object goes to the end, but one that is in this group already stays where
/// it is.
///
/// A move sets the time of the location to `now`, or to a second after the
/// last move if the clock is behind that. An object that comes to another
/// group also remembers the group in which it was. The content and the time of
/// its last change stay (KDBX-10): a merge decides about the place and about
/// the content separately (SYNC-17, SYNC-17a).
///
/// Moving out of the recycle bin is how a deletion is undone. The group from
/// which the object came is [`Group::previous_parent`] or
/// [`crate::model::EntryVersion::previous_parent`].
///
/// # Errors
///
/// * [`EditProblem::UnknownObject`] and [`EditProblem::RepeatedIdentifier`]
///   for the object and for the group,
/// * [`EditProblem::TopmostGroup`] if the object is the topmost group,
/// * [`EditProblem::IntoItself`] if a group would be in itself,
/// * [`crate::Error::LimitExceeded`] if groups would be nested so deeply that
///   the original could not open the file (127 levels), or unknown content so
///   deeply that the file could not be read again,
/// * [`crate::Error::OutOfMemory`].
pub fn move_to(
    database: &mut Database,
    object: Uuid,
    group: Uuid,
    position: Option<usize>,
    now: Time,
) -> Result<bool> {
    let object = find(database, object)?;
    let target = find_group(database, group)?;
    match object {
        Object::Topmost => Err(problem(EditProblem::TopmostGroup)),
        Object::Group(place) => relocate::<Group>(database, &place, &target, position, now),
        Object::Entry(place) => relocate::<Entry>(database, &place, &target, position, now),
    }
}

/// What can be in a group.
pub(super) trait Member: Sized {
    fn list(group: &Group) -> &[Self];
    fn list_mut(group: &mut Group) -> &mut Vec<Self>;
    fn times_mut(&mut self) -> &mut Option<Times>;
    fn previous_parent_mut(&mut self) -> &mut Value<Uuid>;
    /// Checks that a member of a group at the depth `from` can be in a group
    /// at the depth `to`.
    fn check_fits(&self, from: u64, to: u64) -> Result<()>;
    /// Checks that the way to a group does not lead through this member.
    fn check_target(place: &Place, target: &Way) -> Result<()>;
    /// The way to a group after the member at a place is gone.
    fn way_without(place: &Place, target: &Way) -> Vec<usize>;
}

impl Member for Entry {
    fn list(group: &Group) -> &[Self] {
        &group.entries
    }

    fn list_mut(group: &mut Group) -> &mut Vec<Self> {
        &mut group.entries
    }

    fn times_mut(&mut self) -> &mut Option<Times> {
        &mut self.current.times
    }

    fn previous_parent_mut(&mut self) -> &mut Value<Uuid> {
        &mut self.current.previous_parent
    }

    fn check_fits(&self, _: u64, to: u64) -> Result<()> {
        check_entry_fits(self, to)
    }

    fn check_target(_: &Place, _: &Way) -> Result<()> {
        Ok(())
    }

    fn way_without(_: &Place, target: &Way) -> Vec<usize> {
        target.to_vec()
    }
}

impl Member for Group {
    fn list(group: &Group) -> &[Self] {
        &group.groups
    }

    fn list_mut(group: &mut Group) -> &mut Vec<Self> {
        &mut group.groups
    }

    fn times_mut(&mut self) -> &mut Option<Times> {
        &mut self.times
    }

    fn previous_parent_mut(&mut self) -> &mut Value<Uuid> {
        &mut self.previous_parent
    }

    fn check_fits(&self, from: u64, to: u64) -> Result<()> {
        check_group_fits(self, to.saturating_add(1), Some(from.saturating_add(1)))
    }

    fn check_target(place: &Place, target: &Way) -> Result<()> {
        if target.starts_with(&place.way()) {
            return Err(problem(EditProblem::IntoItself));
        }
        Ok(())
    }

    /// The groups behind the one that is gone move up by one.
    fn way_without(place: &Place, target: &Way) -> Vec<usize> {
        let mut way = target.to_vec();
        if target.starts_with(&place.parent)
            && let Some(index) = way.get_mut(place.parent.len())
            && *index > place.index
        {
            *index = index.saturating_sub(1);
        }
        way
    }
}

/// Moves the object at a place, see [`move_to`]. Everything that can fail
/// comes before the first change.
pub(super) fn relocate<T: Member>(
    database: &mut Database,
    place: &Place,
    target: &Way,
    position: Option<usize>,
    now: Time,
) -> Result<bool> {
    T::check_target(place, target)?;
    let source = group_at(&database.root, &place.parent)?;
    let source_uuid = source.uuid;
    let count = T::list(source).len();
    let object = T::list(source).get(place.index);
    let object = object.ok_or(problem(EditProblem::UnknownObject))?;
    let is_same_group = place.parent == target;
    if is_same_group {
        let last = count.saturating_sub(1);
        let position = position.map_or(place.index, |position| position.min(last));
        if position == place.index {
            return Ok(false);
        }
    } else {
        object.check_fits(depth_of(&place.parent), depth_of(target))?;
        let target = T::list_mut(group_at_mut(&mut database.root, target)?);
        target.try_reserve(1).map_err(out_of_memory)?;
    }

    let source = T::list_mut(group_at_mut(&mut database.root, &place.parent)?);
    let mut object = source.remove(place.index);
    note_move(object.times_mut().get_or_insert_default(), now);
    if !is_same_group {
        *object.previous_parent_mut() = source_uuid.into();
    }
    let way = T::way_without(place, target);
    let target = match group_at_mut(&mut database.root, &way) {
        Ok(target) => T::list_mut(target),
        // The way was followed above, so this never happens. The object must
        // not get lost even then.
        Err(_) => T::list_mut(&mut database.root),
    };
    let position = position.unwrap_or(target.len()).min(target.len());
    target.insert(position, object);
    Ok(true)
}
