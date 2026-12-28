//! The records of objects that are deleted for good.

use core::cmp::Reverse;

use super::{
    clock::deletion_time,
    place::{problem, walk},
};
use crate::{
    error::{EditProblem, Result},
    memory::{out_of_memory, push},
    model::{Database, DeletedObject, DeletedObjects, Entry, Group, Time, Unknown, Uuid},
};

/// Records that are not in the database yet.
///
/// A deletion collects them first and writes them before it removes the
/// objects. Writing them is the last step that can fail.
#[derive(Debug, Default)]
pub(super) struct Records {
    /// In the order of the tree.
    records: Vec<(Uuid, Time)>,
}

impl Records {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn len(&self) -> usize {
        self.records.len()
    }

    /// Adds a record for an object of any kind.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub(super) fn add(&mut self, uuid: Uuid, time: Time) -> Result<()> {
        push(&mut self.records, (uuid, time))
    }

    /// Adds a record for an entry.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub(super) fn add_entry(&mut self, entry: &Entry, now: Time) -> Result<()> {
        let times = entry.current.times.as_ref();
        self.add(entry.uuid(), deletion_time(times, now))
    }

    /// Adds records for a group and everything in it.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub(super) fn add_group(&mut self, group: &Group, now: Time) -> Result<()> {
        let mut result = Ok(());
        walk(group, |_, group| {
            let time = deletion_time(group.times.as_ref(), now);
            let entries = &group.entries;
            result = result
                .clone()
                .and_then(|()| self.add(group.uuid, time))
                .and_then(|()| {
                    entries
                        .iter()
                        .try_for_each(|entry| self.add_entry(entry, now))
                });
        });
        result
    }

    /// Puts the records into the list of the database. There is never a second
    /// record for the same object: one that is there already gets the later of
    /// both times. Fails without a change to the database.
    ///
    /// # Errors
    ///
    /// * [`EditProblem::RepeatedIdentifier`] if an object that stays has the
    ///   identifier of one that is deleted,
    /// * [`crate::Error::OutOfMemory`].
    pub(super) fn write(self, database: &mut Database) -> Result<()> {
        if self.records.is_empty() {
            return Ok(());
        }
        let mut sorted = Sorted::new(&self.records)?;
        if sorted.count_objects(database) != self.records.len() {
            return Err(problem(EditProblem::RepeatedIdentifier));
        }
        let mut new = DeletedObjects::default();
        let deleted = database.deleted_objects.as_mut();
        let objects = &mut deleted.unwrap_or(&mut new).objects;
        objects.try_reserve(sorted.0.len()).map_err(out_of_memory)?;

        for object in objects.iter_mut() {
            if let Some(record) = sorted.find(object.uuid) {
                let before = object.deleted.get_or(record.time);
                object.deleted = before.max(record.time).into();
                record.is_written = true;
            }
        }
        for (uuid, _) in self.records {
            if let Some(record) = sorted.find(uuid).filter(|record| !record.is_written) {
                record.is_written = true;
                objects.push(DeletedObject {
                    uuid,
                    deleted: record.time.into(),
                    unknown: Unknown::default(),
                });
            }
        }
        database.deleted_objects.get_or_insert(new);
        Ok(())
    }
}

struct Record {
    uuid: Uuid,
    time: Time,
    is_written: bool,
}

/// The records sorted by identifier, each one once with its latest time. A
/// group can hold a large part of the database, so every search has to be
/// quick.
struct Sorted(Vec<Record>);

impl Sorted {
    fn new(records: &[(Uuid, Time)]) -> Result<Self> {
        let mut sorted = Vec::new();
        sorted
            .try_reserve_exact(records.len())
            .map_err(out_of_memory)?;
        sorted.extend(records.iter().map(|(uuid, time)| Record {
            uuid: *uuid,
            time: *time,
            is_written: false,
        }));
        sorted.sort_unstable_by_key(|record| (record.uuid, Reverse(record.time)));
        sorted.dedup_by_key(|record| record.uuid);
        Ok(Self(sorted))
    }

    fn position(&self, uuid: Uuid) -> Option<usize> {
        let found = self.0.binary_search_by_key(&uuid, |record| record.uuid);
        found.ok()
    }

    fn find(&mut self, uuid: Uuid) -> Option<&mut Record> {
        let position = self.position(uuid)?;
        self.0.get_mut(position)
    }

    /// How many groups, entries and custom icons have one of the identifiers.
    fn count_objects(&self, database: &Database) -> usize {
        let is_meant = |uuid: Uuid| self.position(uuid).is_some();
        let groups = database.groups().map(|group| group.uuid);
        let entries = database.entries().map(Entry::uuid);
        let icons = database.meta.custom_icons.iter().flat_map(|all| &all.icons);
        let icons = icons.filter_map(|icon| icon.uuid);
        let all = groups.chain(entries).chain(icons);
        all.filter(|uuid| is_meant(*uuid)).count()
    }
}
