//! The groups and entries of the merged database (SYNC-16 to SYNC-18a).

use std::collections::{HashMap, HashSet};

use super::{
    ChangedOnBothSides, Conflict, DiscardedMove, Log, Subject,
    deletions::{Rescues, Verdict, change_after, judge},
    encoding::Digester,
    fuller::fill_group,
    histories::{join_marks_of_loser, unite_histories},
    icon_references::Disputed,
    limits::Limits,
    same_version::with_common_forms,
    side::{Both, Index, Placed, Side},
    tree::{Position, place_groups},
    versions::{Key, Location, Versioned, changed, current, key},
};
use crate::{
    error::Result,
    memory::{add, collect, insert, out_of_memory, push},
    model::{Entry, Group, Time, Times, Uuid},
};

/// Most groups inside each other to which moves may lead, unless one side has
/// more already. The original does not open a file with more (KDBX-12).
const DEEPEST_GROUP: u64 = 127;

/// The groups and entries of the merged database, not yet put into each other.
#[derive(Default)]
pub(super) struct Objects {
    /// The entries with the group in which each one is.
    pub(super) entries: HashMap<Uuid, (Entry, Option<Uuid>)>,
    /// The groups without what is in them.
    pub(super) groups: HashMap<Uuid, (Group, Option<Uuid>)>,
    /// The objects that stay although there are records of a deletion. The
    /// records do not count any more.
    pub(super) kept: HashSet<Uuid>,
}

/// An object as both sides have it.
type Versions<'d, T> = Both<Option<Placed<'d, T>>>;

/// What the merge of the objects needs besides them.
pub(super) struct Rules<'r> {
    pub(super) limits: &'r Limits,
    /// The icons that one side has deleted.
    pub(super) icons: &'r Disputed,
    pub(super) digester: &'r mut Digester,
    pub(super) log: &'r mut Log,
}

/// Merges the objects of both sides one by one.
///
/// # Errors
///
/// [`crate::Error::OutOfMemory`].
pub(super) fn merge_objects(sides: &Both<Index<'_>>, rules: &mut Rules<'_>) -> Result<Objects> {
    let rescues = Rescues::find(sides)?;
    let mut objects = Objects::default();
    objects.merge_entries(sides, &rescues, rules)?;
    objects.merge_groups(sides, &rescues, rules)?;
    Ok(objects)
}

/// The identifiers of the objects of both sides, each one once. Those that the
/// local side has come first. The order decides about nothing but the order of
/// the log.
fn identifiers(
    objects: Both<impl Iterator<Item = Uuid>>,
    has_local: impl Fn(&Uuid) -> bool,
) -> Result<Vec<Uuid>> {
    let only_remote = objects.remote.filter(|uuid| !has_local(uuid));
    collect(objects.local.chain(only_remote))
}

/// Whether an object stays although one side has deleted it.
fn verdict<T>(
    sides: &Both<Index<'_>>,
    rescues: &Rescues,
    uuid: Uuid,
    object: &Versions<'_, T>,
    times: impl Fn(&T) -> Option<&Times>,
) -> Verdict {
    let change = |side: Side| {
        let placed = object.get(side).as_ref()?;
        Some(rescues.last_change(side, times(placed.object), placed.parent))
    };
    let changes = Both {
        local: change(Side::Local),
        remote: change(Side::Remote),
    };
    let records = sides.as_ref().map(|side| side.records.get(&uuid).copied());
    judge(&changes, &records)
}

/// The versions of an object to be compared: those of the sides, or their
/// copies with common forms.
fn with_copies<'c, T>(
    versions: Versions<'c, T>,
    copies: Option<&'c Both<Option<T>>>,
) -> Versions<'c, T> {
    let Some(copies) = copies else {
        return versions;
    };
    let place = |side: Side| {
        let placed = (*versions.get(side))?;
        let object = copies.get(side).as_ref()?;
        Some(Placed { object, ..placed })
    };
    Both {
        local: place(Side::Local),
        remote: place(Side::Remote),
    }
}

impl Objects {
    fn merge_entries(
        &mut self,
        sides: &Both<Index<'_>>,
        rescues: &Rescues,
        rules: &mut Rules<'_>,
    ) -> Result<()> {
        let entries = sides.as_ref();
        let entries = entries.map(|side| side.database.entries().map(Entry::uuid));
        for uuid in identifiers(entries, |uuid| sides.local.entries.contains_key(uuid))? {
            let entry = sides.as_ref().map(|side| side.entries.get(&uuid).copied());
            let verdict = verdict(sides, rescues, uuid, &entry, |entry| {
                entry.current.times.as_ref()
            });
            if matches!(verdict, Verdict::Deleted(_)) {
                continue;
            }
            let kept_after = self.keep(uuid, verdict)?;
            // Not those of the copies: these can have got the group in which the entry
            // was before from another move in the same second.
            let place =
                |entry: Placed<'_, Entry>| Location::of(&entry.object.current, entry.parent);
            let places = entry.map(|entry| entry.map(place));
            let objects = entry.map(|entry| entry.map(|entry| entry.object));
            let copies = with_common_forms(&objects, rules.icons, rules.digester)?;
            let entry = with_copies(entry, copies.as_ref());
            if let Some(merged) = merge_entry(&entry, places, kept_after, rules)? {
                insert(&mut self.entries, uuid, merged)?;
            }
        }
        Ok(())
    }

    fn merge_groups(
        &mut self,
        sides: &Both<Index<'_>>,
        rescues: &Rescues,
        rules: &mut Rules<'_>,
    ) -> Result<()> {
        let root = sides.local.database.root.uuid;
        let groups = sides.as_ref();
        let groups = groups.map(|side| side.database.groups().map(|group| group.uuid));
        let groups = identifiers(groups, |uuid| sides.local.groups.contains_key(uuid))?;
        let of = |uuid: &Uuid| sides.as_ref().map(|side| side.groups.get(uuid).copied());
        let places = collect(groups.iter().map(|uuid| {
            let place = |group: Placed<'_, Group>| Location::of(group.object, group.parent);
            (*uuid, of(uuid).map(|group| group.map(place)))
        }))?;
        let deepest = DEEPEST_GROUP.max(sides.local.depth).max(sides.remote.depth);
        let mut positions = place_groups(&places, root, deepest)?;

        let mut deleted = HashSet::new();
        for (uuid, places) in places {
            // The topmost group is in no other one, but it can have a time.
            let own = || {
                Some(Position {
                    location: Location::newer_of(places)?,
                    discarded: None,
                })
            };
            let Some(position) = positions.remove(&uuid).or_else(own) else {
                continue;
            };
            let group = of(&uuid);
            let verdict = verdict(sides, rescues, uuid, &group, |group| group.times.as_ref());
            if matches!(verdict, Verdict::Deleted(_)) {
                add(&mut deleted, uuid)?;
            }
            let kept_after = self.keep(uuid, verdict)?;
            if let Some(side) = position.discarded {
                push(
                    &mut rules.log.discarded_moves,
                    DiscardedMove { group: uuid, side },
                )?;
            }
            let objects = group.map(|group| group.map(|group| group.object));
            let copies = with_common_forms(&objects, rules.icons, rules.digester)?;
            let group = with_copies(group, copies.as_ref());
            let location = &position.location;
            let merged = merge_group(&group, kept_after, location, rules)?;
            if let Some(merged) = merged {
                insert(&mut self.groups, uuid, (merged, location.parent))?;
            }
        }
        self.remove_empty(root, &deleted)
    }

    /// Notes that an object stays. Returns the time after which it has to count
    /// as changed.
    fn keep(&mut self, uuid: Uuid, verdict: Verdict) -> Result<Option<Time>> {
        let Verdict::Kept(deleted) = verdict else {
            return Ok(None);
        };
        add(&mut self.kept, uuid)?;
        Ok(deleted)
    }

    /// Removes the groups that were deleted and in which nothing is left. The
    /// others stay, and their records go (SYNC-18a).
    fn remove_empty(&mut self, root: Uuid, deleted: &HashSet<Uuid>) -> Result<()> {
        let mut occupied: HashSet<Uuid> = HashSet::new();
        for parent in self.entries.values().filter_map(|(_, parent)| *parent) {
            add(&mut occupied, parent)?;
        }
        for uuid in self.bottom_up(root)? {
            if deleted.contains(&uuid) {
                if !occupied.contains(&uuid) {
                    self.groups.remove(&uuid);
                    continue;
                }
                add(&mut self.kept, uuid)?;
            }
            if let Some(parent) = self.groups.get(&uuid).and_then(|(_, parent)| *parent) {
                add(&mut occupied, parent)?;
            }
        }
        Ok(())
    }

    /// The identifiers of all groups, each one behind those in it.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub(super) fn bottom_up(&self, root: Uuid) -> Result<Vec<Uuid>> {
        let mut inner: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
        for (uuid, (_, parent)) in &self.groups {
            if let Some(parent) = parent {
                inner.try_reserve(1).map_err(out_of_memory)?;
                push(inner.entry(*parent).or_default(), *uuid)?;
            }
        }
        let mut order = Vec::new();
        let mut open = Vec::new();
        push(&mut open, root)?;
        while let Some(uuid) = open.pop() {
            push(&mut order, uuid)?;
            for uuid in inner.remove(&uuid).unwrap_or_default() {
                push(&mut open, uuid)?;
            }
        }
        order.reverse();
        Ok(order)
    }
}

/// Makes an object that a deletion did not remove count as changed after it.
fn change_kept(version: &mut impl Versioned, kept_after: Option<Time>) {
    if let Some(deleted) = kept_after {
        let times = version.times_mut().get_or_insert_default();
        change_after(&mut times.last_modified, deleted);
    }
}

/// The merged entry with the group in which it is.
fn merge_entry(
    entry: &Versions<'_, Entry>,
    places: Both<Option<Location>>,
    kept_after: Option<Time>,
    rules: &mut Rules<'_>,
) -> Result<Option<(Entry, Option<Uuid>)>> {
    let Some(location) = Location::newer_of(places) else {
        return Ok(None);
    };
    let both = match (entry.local, entry.remote) {
        (Some(local), Some(remote)) => Both { local, remote },
        (Some(only), None) | (None, Some(only)) => Both {
            local: only,
            remote: only,
        },
        (None, None) => return Ok(None),
    };
    let entries = both.map(|entry| entry.object);
    // An entry that gets a later time is not the same as on a side any more. So its
    // history is put together as for other ones, and the next merge finds nothing to
    // do there.
    let is_same = entries.is_same() && both.map(|entry| entry.parent).is_same();
    if is_same && kept_after.is_none() {
        return Ok(Some((entries.local.copy_to_keep()?, both.local.parent)));
    }
    let versions = entries.map(|entry| &entry.current);
    let keys = versions.try_map(|version| key(version, rules.digester))?;
    let winner = keys.greater();
    let mut merged = current(&versions, &keys, winner, &location, rules.digester)?;
    change_kept(&mut merged, kept_after);
    let current = Key {
        time: changed(&merged),
        checksum: keys.get(winner).checksum,
    };
    if !keys.is_same() {
        let loser = entries.get(winner.other());
        join_marks_of_loser(&mut merged, current, loser, rules.digester)?;
    }
    let (history, lost) = unite_histories(&entries, &keys, current, rules.limits, rules.digester)?;
    if let Some(lost) = lost {
        let list = if lost.is_certain {
            &mut rules.log.changed_on_both_sides
        } else {
            &mut rules.log.possibly_changed_on_both_sides
        };
        let named = ChangedOnBothSides {
            entry: merged.uuid,
            modified: lost.key.time,
            checksum: lost.key.checksum,
            is_kept: lost.is_kept,
        };
        push(list, named)?;
    }
    let merged = Entry {
        current: merged,
        history,
    };
    Ok(Some((merged, location.parent)))
}

/// The merged group without what is in it.
fn merge_group(
    group: &Versions<'_, Group>,
    kept_after: Option<Time>,
    location: &Location,
    rules: &mut Rules<'_>,
) -> Result<Option<Group>> {
    let mut merged = match (group.local, group.remote) {
        (Some(local), Some(remote)) => {
            let groups = Both { local, remote };
            let mut groups = groups.try_map(|group| group.object.copy_alone())?;
            // The state of the view belongs to the device.
            let view = &groups.local;
            let expanded = view.expanded.clone();
            let top = view.last_top_visible_entry.clone();
            groups.remote.expanded = expanded;
            groups.remote.last_top_visible_entry = top;
            let keys = groups.as_ref();
            let keys = keys.try_map(|group| key(group, rules.digester))?;
            let winner = keys.as_ref().map(|key| key.time).later();
            if keys.local.time == keys.remote.time && !keys.is_same() {
                let conflict = Conflict {
                    subject: Subject::Group(groups.local.uuid),
                    discarded: winner.other(),
                };
                push(&mut rules.log.conflicts, conflict)?;
                // The program that has written the target may not know the tags. That
                // its group counts for the rest does not say that it has none.
                fill_group(&mut groups.remote, &groups.local, rules.digester)?;
            }
            let groups = groups.as_ref();
            current(&groups, &keys, winner, location, rules.digester)?
        }
        (Some(only), None) | (None, Some(only)) => only.object.copy_alone()?,
        (None, None) => return Ok(None),
    };
    change_kept(&mut merged, kept_after);
    Ok(Some(merged))
}
