//! The list of everything that was ever entered, kept without any knowledge of
//! merges and syncs.

use std::collections::{BTreeMap, HashSet};

use keemesh_core::model::{Database, DeletedObject, Entry, Time, Uuid};

use crate::format::Content;

/// A content that somebody has entered once. No other one is the same.
#[derive(Debug, Clone)]
pub(crate) struct Entered {
    pub(crate) entry: Uuid,
    pub(crate) text: String,
    /// The time of the change, as it is in the database.
    pub(crate) time: Time,
}

/// An entry that somebody has deleted for good.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Removed {
    pub(crate) entry: Uuid,
    pub(crate) time: Time,
}

/// What was entered and deleted. It counts from the moment at which it is in a
/// working copy: what is only in memory goes with the program.
#[derive(Debug, Clone, Default)]
pub(crate) struct Ledger {
    pub(crate) entered: Vec<Entered>,
    pub(crate) removed: Vec<Removed>,
}

/// Every text of every version of every entry.
pub(crate) fn texts(database: &Database) -> HashSet<(Uuid, String)> {
    let mut out = HashSet::new();
    for entry in database.entries() {
        for field in entry.versions().flat_map(|version| &version.fields) {
            out.insert((entry.uuid(), field.value.expose().to_owned()));
        }
    }
    out
}

/// Whether the history of an entry is full with versions that are not older than
/// this time (KDBX-11).
fn is_beyond_limit(database: &Database, entry: Uuid, time: Time) -> bool {
    let Some(limit) = database.meta.history_max_items() else {
        return false;
    };
    database.entry(entry).is_some_and(|entry| {
        let earlier = entry.earlier_versions().iter();
        let times = earlier.map(|version| version.times.as_ref().unwrap().last_modified.get());
        let newer = times.filter(|other| other.unwrap() >= time).count();
        u64::try_from(newer).unwrap() >= limit
    })
}

/// Whether a database lacks nothing of the entries of another one except for
/// versions that its limited history has dropped.
///
/// A version counts by its texts. An entry that comes back after it was deleted
/// gets another time (SYNC-18a), and the version with the old time is no loss.
pub(crate) fn has_only_dropped(database: &Database, other: &Database) -> bool {
    let found = texts(database);
    let has_entries = other.entries().all(|entry| {
        let uuid = entry.uuid();
        entry.versions().all(|version| {
            let mut fields = version.fields.iter();
            let time = version.times.as_ref().unwrap().last_modified.get();
            fields.all(|field| found.contains(&(uuid, field.value.expose().to_owned())))
                || is_beyond_limit(database, uuid, time.unwrap())
        })
    });
    has_entries
        && records(other).all(|record| {
            let mut own = records(database).filter(|own| own.uuid == record.uuid);
            own.any(|own| own.deleted.get() >= record.deleted.get())
                || database.entry(record.uuid).is_some()
        })
}

fn records(database: &Database) -> impl Iterator<Item = &DeletedObject> {
    database.deleted_objects.iter().flat_map(|all| &all.objects)
}

impl Ledger {
    pub(crate) fn append(&mut self, more: &mut Self) {
        self.entered.append(&mut more.entered);
        self.removed.append(&mut more.removed);
    }

    /// Forgets what is in none of these databases. Somebody has thrown it away on
    /// purpose, together with the only file that had it.
    pub(crate) fn keep_only<'a>(&mut self, databases: impl Iterator<Item = &'a Database>) {
        let all: HashSet<_> = databases.flat_map(texts).collect();
        self.entered
            .retain(|entered| all.contains(&(entered.entry, entered.text.clone())));
    }

    /// A content without the entries that somebody has deleted since their last
    /// change (SYNC-18).
    ///
    /// Such an entry can come back from a device that has changed it later. It
    /// has only the versions then that it has there.
    pub(crate) fn without_removed(&self, content: &Content) -> Content {
        let mut content = content.clone();
        let is_removed = |entry: &Entry| {
            let times = entry.current.times.as_ref().unwrap();
            let last = times.last_modified.get().max(times.location_changed.get());
            let mut removed = self.removed.iter();
            removed.any(|removed| removed.entry == entry.uuid() && Some(removed.time) >= last)
        };
        let mut groups = vec![&mut content.database.root];
        while let Some(group) = groups.pop() {
            group.entries.retain(|entry| !is_removed(entry));
            groups.extend(&mut group.groups);
        }
        content
    }

    /// What is missing in a database without a reason.
    ///
    /// * Whatever was entered before somebody has deleted the entry may be gone,
    ///   but nothing later (SYNC-18).
    /// * A history that is full may lack what is older (KDBX-11). A merge can keep
    ///   an even older one on top of the limit.
    pub(crate) fn missing_in(&self, database: &Database) -> Vec<Entered> {
        let found = texts(database);
        let mut removed: BTreeMap<Uuid, Time> = BTreeMap::new();
        for one in &self.removed {
            let latest = removed.entry(one.entry).or_insert(one.time);
            *latest = one.time.max(*latest);
        }
        let is_explained = |entered: &Entered| {
            let is_deleted = removed
                .get(&entered.entry)
                .is_some_and(|time| entered.time <= *time);
            is_deleted || is_beyond_limit(database, entered.entry, entered.time)
        };
        let missing = self.entered.iter().filter(|entered| {
            !found.contains(&(entered.entry, entered.text.clone())) && !is_explained(entered)
        });
        missing.cloned().collect()
    }
}
