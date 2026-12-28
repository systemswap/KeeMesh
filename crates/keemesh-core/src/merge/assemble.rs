//! Puts the merged groups and entries into each other.
//!
//! The order in a group comes from the side on which one of the common objects
//! in it was moved last. What only the other side has comes behind the object
//! that stands in front of it there. The order says nothing about the content
//! and is never a reason to write a file.

use std::collections::{HashMap, HashSet};

use super::{
    MergeProblem,
    lists::{leading, unite_order},
    objects::Objects,
    side::{Both, Index, Side},
    versions::Versioned,
};
use crate::{
    error::{Error, Result},
    memory::{add, collect, insert, out_of_memory, push},
    model::{Group, Time, Uuid},
};

/// The topmost group of the merged database with everything in it.
///
/// # Errors
///
/// * [`MergeProblem::NotProven`] if a group or an entry would not be in it,
/// * [`Error::OutOfMemory`].
pub(super) fn assemble(sides: &Both<Index<'_>>, mut objects: Objects) -> Result<Group> {
    let root = &sides.local.database.root;
    let mut members: HashMap<Uuid, Members> = HashMap::new();
    for (uuid, (_, parent)) in &objects.entries {
        if let Some(parent) = parent {
            members.try_reserve(1).map_err(out_of_memory)?;
            push(&mut members.entry(*parent).or_default().entries, *uuid)?;
        }
    }
    for (uuid, (_, parent)) in &objects.groups {
        if let Some(parent) = parent {
            members.try_reserve(1).map_err(out_of_memory)?;
            push(&mut members.entry(*parent).or_default().groups, *uuid)?;
        }
    }
    let mut finished: HashMap<Uuid, Group> = HashMap::new();
    for uuid in objects.bottom_up(root.uuid)? {
        let Some((mut group, _)) = objects.groups.remove(&uuid) else {
            continue;
        };
        let own = members.remove(&uuid).unwrap_or_default();
        let before = sides.as_ref().map(|side| side.groups.get(&uuid));
        let entries = before.try_map(|group| {
            let entries = group.iter().flat_map(|group| &group.object.entries);
            collect(entries.map(|entry| (entry.uuid(), moved(&entry.current))))
        })?;
        for entry in in_order(own.entries, &entries)? {
            let entry = objects.entries.remove(&entry);
            entry.map_or(Ok(()), |(entry, _)| push(&mut group.entries, entry))?;
        }
        let groups = before.try_map(|group| {
            let groups = group.iter().flat_map(|group| &group.object.groups);
            collect(groups.map(|group| (group.uuid, moved(group))))
        })?;
        for inner in in_order(own.groups, &groups)? {
            let inner = finished.remove(&inner);
            inner.map_or(Ok(()), |inner| push(&mut group.groups, inner))?;
        }
        insert(&mut finished, uuid, group)?;
    }
    let whole = finished.remove(&root.uuid);
    // What is left has no way to the topmost group. It would just be gone.
    let is_complete =
        finished.is_empty() && objects.groups.is_empty() && objects.entries.is_empty();
    match whole {
        Some(whole) if is_complete => Ok(whole),
        _ => Err(Error::Merge(MergeProblem::NotProven)),
    }
}

/// What is in a group, in no order.
#[derive(Default)]
struct Members {
    entries: Vec<Uuid>,
    groups: Vec<Uuid>,
}

fn moved(version: &impl Versioned) -> Option<Time> {
    version.times()?.location_changed.get()
}

/// The members of a group in their order. `before` is what each side has in
/// this group, with the time at which it was moved there.
fn in_order(mut members: Vec<Uuid>, before: &Both<Vec<(Uuid, Option<Time>)>>) -> Result<Vec<Uuid>> {
    members.sort_unstable();
    let stays = |uuid: &Uuid| members.binary_search(uuid).is_ok();
    let lists = before.as_ref().try_map(|list| {
        let list = list.iter().filter(|(uuid, _)| stays(uuid));
        collect(list.copied())
    })?;
    let known = lists.as_ref().try_map(|list| {
        let mut known = HashSet::new();
        for (uuid, _) in list {
            add(&mut known, *uuid)?;
        }
        Ok(known)
    })?;
    // The newest move of a common object decides, then the second newest, and so
    // on. The newest one alone is not enough: an object that only one side had
    // is a common one in the next merge, and its time would then say something
    // else.
    let moves = |side: Side| {
        let common = lists.get(side).iter();
        let common = common.filter(|(uuid, _)| known.get(side.other()).contains(uuid));
        let mut moves = collect(common.map(|(_, time)| *time))?;
        moves.sort_unstable_by(|left, right| right.cmp(left));
        Ok(moves)
    };
    let moves = Both {
        local: moves(Side::Local)?,
        remote: moves(Side::Remote)?,
    };
    let keys = lists.try_map(|list| collect(list.into_iter().map(|(uuid, _)| uuid)))?;
    let side = if moves.is_same() {
        leading(&keys)?
    } else {
        moves.greater()
    };
    let mut order = unite_order(keys.get(side), keys.get(side.other()))?;
    // What was in this group on neither side comes at the end.
    for uuid in members {
        if !known.local.contains(&uuid) && !known.remote.contains(&uuid) {
            push(&mut order, uuid)?;
        }
    }
    Ok(order)
}
