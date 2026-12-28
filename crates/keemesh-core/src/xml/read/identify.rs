//! Gives an identifier to groups and entries that have none in the file.
//!
//! Nothing can refer to an object without an identifier, neither in the same
//! database nor from another device. A random one would make a new object of
//! it whenever the file is opened, and a merge of two devices would keep all
//! of them. The identifier is therefore calculated from what is in the file:
//! everybody who opens it finds the same one, and the first save makes it
//! permanent.

use std::collections::{HashMap, HashSet};

use super::{count, tree::name_versions};
use crate::{
    crypto::CommonStart,
    error::Result,
    memory::{out_of_memory, push},
    model::{Database, Entry, Group, Times, Uuid},
    xml::Remarks,
};

/// Separates these hashes from all others.
const DOMAIN: &[u8] = b"KeeMesh: object without an identifier\0";

/// The kinds of objects. A group and an entry with the same name are not the
/// same.
#[derive(Clone, Copy)]
enum Kind {
    Group = 1,
    Entry = 2,
}

/// Gives every group and every entry without an identifier one. The rest of
/// the database stays as it is.
///
/// # Errors
///
/// [`crate::Error::OutOfMemory`].
pub(super) fn name_objects(database: &mut Database, remarks: &mut Remarks) -> Result<()> {
    let is_nameless = |group: &Group| {
        let mut entries = group.entries.iter();
        group.uuid.is_zero() || entries.any(|entry| entry.uuid().is_zero())
    };
    if !database.groups().any(is_nameless) {
        return Ok(());
    }
    let mut names = Names {
        taken: taken(database)?,
        next: HashMap::new(),
        remarks,
    };
    let root = &mut database.root;
    if root.uuid.is_zero() {
        root.uuid = names.for_group(None, root)?;
    }
    // From the top down: the identifier of a group is part of those of the
    // objects in it.
    let mut open = vec![root];
    while let Some(group) = open.pop() {
        let parent = Some(group.uuid);
        for entry in &mut group.entries {
            if entry.uuid().is_zero() {
                entry.current.uuid = names.for_entry(parent, entry)?;
                name_versions(entry);
            }
        }
        for inner in &mut group.groups {
            if inner.uuid.is_zero() {
                inner.uuid = names.for_group(parent, inner)?;
            }
        }
        // The next one to be taken is the first one of the document.
        for inner in group.groups.iter_mut().rev() {
            push(&mut open, inner)?;
        }
    }
    Ok(())
}

/// All identifiers of groups and entries, and the one that means "none".
/// Those of deleted objects are not among them: if the object was given its
/// identifier by another device and deleted there, it is this one that was
/// deleted.
fn taken(database: &Database) -> Result<HashSet<Uuid>> {
    let mut taken = HashSet::new();
    let mut add = |uuid| {
        taken.try_reserve(1).map_err(out_of_memory)?;
        taken.insert(uuid);
        Ok(())
    };
    add(Uuid::ZERO)?;
    for group in database.groups() {
        add(group.uuid)?;
        group
            .entries
            .iter()
            .map(Entry::uuid)
            .try_for_each(&mut add)?;
    }
    Ok(taken)
}

struct Names<'r> {
    taken: HashSet<Uuid>,
    /// The next number for objects that are equal in everything that counts
    /// here, by the hash of the first of them. Without it a million of them
    /// would be compared with each other.
    next: HashMap<[u8; 32], u64>,
    remarks: &'r mut Remarks,
}

impl Names<'_> {
    fn for_group(&mut self, parent: Option<Uuid>, group: &Group) -> Result<Uuid> {
        self.derive(Kind::Group, parent, group.times.as_ref(), group.name())
    }

    fn for_entry(&mut self, parent: Option<Uuid>, entry: &Entry) -> Result<Uuid> {
        let current = &entry.current;
        self.derive(Kind::Entry, parent, current.times.as_ref(), current.title())
    }

    /// The first 16 bytes of a hash over the kind, the identifier of the group
    /// above, the time of the creation, the name and a number. The number
    /// starts at zero and goes up until the identifier is free. Objects that
    /// are equal get theirs in the order of the document.
    ///
    /// Each part has a fixed length or its length in front, so two different
    /// objects are never the same text for the hash.
    fn derive(
        &mut self,
        kind: Kind,
        parent: Option<Uuid>,
        times: Option<&Times>,
        name: &str,
    ) -> Result<Uuid> {
        count(&mut self.remarks.created_uuids);
        let created = times.and_then(|times| times.created.get());
        let seconds = created.map_or(0, |time| time.seconds());
        let length = u64::try_from(name.len()).unwrap_or(u64::MAX);
        // A file can have any number of objects with exactly the identifiers
        // that this one would get, and a name of hundreds of MiB. The name is
        // read once and not again for every number.
        let start = CommonStart::new(&[
            DOMAIN,
            &[
                kind as u8,
                u8::from(parent.is_some()),
                u8::from(created.is_some()),
            ],
            parent.unwrap_or(Uuid::ZERO).as_bytes(),
            &seconds.to_le_bytes(),
            &length.to_le_bytes(),
            name.as_bytes(),
        ]);
        let hash = |number: u64| start.finish(&number.to_le_bytes());
        let first = hash(0);
        self.next.try_reserve(1).map_err(out_of_memory)?;
        self.taken.try_reserve(1).map_err(out_of_memory)?;
        let next = self.next.entry(first).or_insert(0);
        loop {
            let number = *next;
            *next = next.saturating_add(1);
            let bytes = if number == 0 { first } else { hash(number) };
            let [uuid @ .., _, _, _, _, _, _, _, _, _, _, _, _, _, _, _, _] = bytes;
            let uuid = Uuid::from_bytes(uuid);
            if self.taken.insert(uuid) {
                return Ok(uuid);
            }
        }
    }
}
