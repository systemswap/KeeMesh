//! The two versions that are merged, and how an object is found in them.

use std::collections::{HashMap, HashSet, hash_map};

use super::{MergeProblem, ObjectKind};
use crate::{
    error::{Error, Result},
    memory::{self, out_of_memory, push},
    model::{CustomIcon, Database, DeletedObject, Entry, Group, Uuid},
};

/// One of the two versions that are merged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    /// The first one, usually the one on this device.
    Local,
    /// The other one.
    Remote,
}

impl Side {
    pub(super) fn other(self) -> Self {
        match self {
            Side::Local => Side::Remote,
            Side::Remote => Side::Local,
        }
    }
}

/// Something of both sides.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Both<T> {
    pub(super) local: T,
    pub(super) remote: T,
}

impl<T> Both<T> {
    pub(super) fn get(&self, side: Side) -> &T {
        match side {
            Side::Local => &self.local,
            Side::Remote => &self.remote,
        }
    }

    pub(super) fn get_mut(&mut self, side: Side) -> &mut T {
        match side {
            Side::Local => &mut self.local,
            Side::Remote => &mut self.remote,
        }
    }

    pub(super) fn into_side(self, side: Side) -> T {
        match side {
            Side::Local => self.local,
            Side::Remote => self.remote,
        }
    }

    pub(super) fn as_ref(&self) -> Both<&T> {
        Both {
            local: &self.local,
            remote: &self.remote,
        }
    }

    pub(super) fn map<U>(self, mut change: impl FnMut(T) -> U) -> Both<U> {
        Both {
            local: change(self.local),
            remote: change(self.remote),
        }
    }

    pub(super) fn try_map<U>(self, mut change: impl FnMut(T) -> Result<U>) -> Result<Both<U>> {
        Ok(Both {
            local: change(self.local)?,
            remote: change(self.remote)?,
        })
    }

    pub(super) fn into_iter(self) -> impl Iterator<Item = T> {
        [self.local, self.remote].into_iter()
    }

    /// The side with the greater value. The local one if both are equal.
    pub(super) fn greater(&self) -> Side
    where
        T: Ord,
    {
        if self.remote > self.local {
            Side::Remote
        } else {
            Side::Local
        }
    }

    /// The side with the later time. The remote one if both have the same or none
    /// has any: then nothing says which side is newer, and what is at the target
    /// counts. It is the same for all devices, so they come together there, and
    /// nobody has to write a file for that.
    pub(super) fn later(&self) -> Side
    where
        T: Ord,
    {
        if self.local > self.remote {
            Side::Local
        } else {
            Side::Remote
        }
    }

    pub(super) fn is_same(&self) -> bool
    where
        T: PartialEq,
    {
        self.local == self.remote
    }
}

impl<T> Both<Option<T>> {
    /// The value of the only side that has one.
    pub(super) fn only(self) -> Option<(Side, T)> {
        match (self.local, self.remote) {
            (Some(own), None) => Some((Side::Local, own)),
            (None, Some(own)) => Some((Side::Remote, own)),
            (Some(_), Some(_)) | (None, None) => None,
        }
    }
}

/// A group or an entry with the group in which it is.
#[derive(Debug)]
pub(super) struct Placed<'d, T> {
    pub(super) object: &'d T,
    /// `None` only for the topmost group.
    pub(super) parent: Option<Uuid>,
}

impl<T> Clone for Placed<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Placed<'_, T> {}

/// One version of the database, in which every object is found by its
/// identifier.
pub(super) struct Index<'d> {
    pub(super) database: &'d Database,
    pub(super) groups: HashMap<Uuid, Placed<'d, Group>>,
    pub(super) entries: HashMap<Uuid, Placed<'d, Entry>>,
    /// The custom icons that have an identifier.
    pub(super) icons: HashMap<Uuid, &'d CustomIcon>,
    /// The newest record of the deletion for each object.
    pub(super) records: HashMap<Uuid, &'d DeletedObject>,
    /// Number of groups inside each other, the topmost one included.
    pub(super) depth: u64,
}

impl<'d> Index<'d> {
    /// # Errors
    ///
    /// * [`MergeProblem::RepeatedIdentifier`] if two objects have the same
    ///   identifier,
    /// * [`Error::OutOfMemory`].
    pub(super) fn new(database: &'d Database) -> Result<Self> {
        let mut index = Self {
            database,
            groups: HashMap::new(),
            entries: HashMap::new(),
            icons: HashMap::new(),
            records: HashMap::new(),
            depth: 0,
        };
        let mut open: Vec<(&Group, Option<Uuid>, u64)> = Vec::new();
        push(&mut open, (&database.root, None, 1))?;
        while let Some((group, parent, depth)) = open.pop() {
            index.depth = index.depth.max(depth);
            let object = group;
            add(&mut index.groups, group.uuid, Placed { object, parent })?;
            let parent = Some(group.uuid);
            for object in &group.entries {
                add(&mut index.entries, object.uuid(), Placed { object, parent })?;
            }
            for inner in &group.groups {
                push(&mut open, (inner, parent, depth.saturating_add(1)))?;
            }
        }
        let icons = database.meta.custom_icons.iter().flat_map(|all| &all.icons);
        for icon in icons {
            if let Some(uuid) = icon.uuid {
                add(&mut index.icons, uuid, icon)?;
            }
        }
        let is_unique = |uuid: &Uuid| !index.groups.contains_key(uuid);
        let mut others = index.entries.keys().chain(index.icons.keys());
        let is_shared = |uuid: &Uuid| index.entries.contains_key(uuid);
        if !others.all(is_unique) || index.icons.keys().any(is_shared) {
            return Err(Error::Merge(MergeProblem::RepeatedIdentifier));
        }
        let records = database.deleted_objects.iter().flat_map(|all| &all.objects);
        for record in records {
            index.records.try_reserve(1).map_err(out_of_memory)?;
            let newest = index.records.entry(record.uuid).or_insert(record);
            *newest = newest_record(newest, record);
        }
        Ok(index)
    }

    /// The entries that another version has exactly as they are here, with
    /// their histories, wherever they are.
    ///
    /// # Errors
    ///
    /// [`Error::OutOfMemory`].
    pub(super) fn same_entries(&self, other: &Self) -> Result<HashSet<Uuid>> {
        let mut same = HashSet::new();
        for (uuid, entry) in &self.entries {
            let other = other.entries.get(uuid);
            if other.is_some_and(|other| other.object == entry.object) {
                memory::add(&mut same, *uuid)?;
            }
        }
        Ok(same)
    }

    pub(super) fn knows(&self, kind: ObjectKind, uuid: Uuid) -> bool {
        match kind {
            ObjectKind::Group => self.groups.contains_key(&uuid),
            ObjectKind::Entry => self.entries.contains_key(&uuid),
            ObjectKind::Icon => self.icons.contains_key(&uuid),
        }
    }
}

/// The later one of two records. Of two with the same time it is always the
/// same one, whichever comes first.
fn newest_record<'d>(one: &'d DeletedObject, other: &'d DeletedObject) -> &'d DeletedObject {
    let key = |record: &'d DeletedObject| (record.deleted.get(), record);
    if key(other) > key(one) { other } else { one }
}

fn add<T>(all: &mut HashMap<Uuid, T>, uuid: Uuid, object: T) -> Result<()> {
    all.try_reserve(1).map_err(out_of_memory)?;
    match all.entry(uuid) {
        hash_map::Entry::Occupied(_) => Err(Error::Merge(MergeProblem::RepeatedIdentifier)),
        hash_map::Entry::Vacant(place) => {
            place.insert(object);
            Ok(())
        }
    }
}

/// Checks that no identifier belongs to objects of different kinds on the two
/// sides.
///
/// # Errors
///
/// [`MergeProblem::MixedKinds`].
pub(super) fn check_kinds(sides: &Both<Index<'_>>) -> Result<()> {
    let local = &sides.local;
    let others = sides
        .remote
        .groups
        .keys()
        .map(|uuid| (ObjectKind::Group, *uuid));
    let others = others.chain(
        sides
            .remote
            .entries
            .keys()
            .map(|uuid| (ObjectKind::Entry, *uuid)),
    );
    let mut others = others.chain(
        sides
            .remote
            .icons
            .keys()
            .map(|uuid| (ObjectKind::Icon, *uuid)),
    );
    let is_other_kind = |(kind, uuid): (ObjectKind, Uuid)| {
        let kinds = [ObjectKind::Group, ObjectKind::Entry, ObjectKind::Icon].into_iter();
        let mut kinds = kinds.filter(|other| *other != kind);
        kinds.any(|other| local.knows(other, uuid))
    };
    if others.any(is_other_kind) {
        return Err(Error::Merge(MergeProblem::MixedKinds));
    }
    Ok(())
}
