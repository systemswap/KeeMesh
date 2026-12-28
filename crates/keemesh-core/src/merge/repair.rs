//! Makes the identifiers in a database unique.
//!
//! A merge finds the objects of the other side by their identifiers. Some
//! programs and some manual edits leave two objects with the same one, and
//! then nobody can say which of them the other device means.

use std::collections::{HashMap, HashSet};

use super::{Checksum, ObjectKind, encoding::Digester};
use crate::{
    crypto::sha256,
    error::Result,
    memory::{add, insert, out_of_memory, push},
    model::{Database, Entry, Group, Uuid, Value},
};

/// Separates these hashes from all others.
const DOMAIN: &[u8] = b"KeeMesh: object with a repeated identifier\0";

/// An object that got another identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Repaired {
    /// What kind of object it is.
    pub kind: ObjectKind,
    /// The identifier that it shared with another object.
    pub before: Uuid,
    /// The one that it has now.
    pub after: Uuid,
}

/// Gives every object an identifier of its own and says which ones got
/// another one. Nothing is removed, and no object counts as changed.
///
/// * Of several groups and entries with the same identifier the first one of
///   the document keeps it, so everything that refers to it means this one.
/// * Of several custom icons the last one keeps it, because it is the one that
///   groups and entries with this identifier show, see
///   [`crate::model::Meta::custom_icon`]. If a group or an entry has the
///   identifier, all these icons get another one, and what showed the last of
///   them still does.
/// * The new identifiers come from the old one and the content. Two devices
///   that repair the same file on their own choose the same ones. Random ones
///   would double the objects in the next merge.
///
/// # Errors
///
/// [`crate::Error::OutOfMemory`].
pub fn repair(database: &mut Database) -> Result<Vec<Repaired>> {
    let mut names = Names::new(database)?;
    if names.is_unique {
        return Ok(Vec::new());
    }
    let mut seen = HashSet::new();
    let mut is_first = |uuid: Uuid| add(&mut seen, uuid);
    let mut open: Vec<&mut Group> = vec![&mut database.root];
    while let Some(group) = open.pop() {
        if !is_first(group.uuid)? {
            let checksum = names.digester.group(group)?;
            group.uuid = names.derive(ObjectKind::Group, group.uuid, checksum)?;
        }
        for entry in &mut group.entries {
            if !is_first(entry.uuid())? {
                let checksum = names.digester.version(&entry.current)?;
                let uuid = names.derive(ObjectKind::Entry, entry.uuid(), checksum)?;
                rename(entry, uuid);
            }
        }
        // The next one to be taken is the first one of the document.
        for inner in group.groups.iter_mut().rev() {
            push(&mut open, inner)?;
        }
    }
    let mut moved: HashMap<Uuid, Uuid> = HashMap::new();
    let mut seen_icons = HashSet::new();
    let icons = database.meta.custom_icons.iter_mut();
    for icon in icons.flat_map(|all| &mut all.icons).rev() {
        let Some(uuid) = icon.uuid else {
            continue;
        };
        let is_last = add(&mut seen_icons, uuid)?;
        let is_shared = seen.contains(&uuid);
        if is_last && !is_shared {
            continue;
        }
        let checksum = names.digester.icon(icon)?;
        let derived = names.derive(ObjectKind::Icon, uuid, checksum)?;
        icon.uuid = Some(derived);
        if is_last {
            insert(&mut moved, uuid, derived)?;
        }
    }
    if !moved.is_empty() {
        database.change_icon_references(|reference: &mut Value<Uuid>| {
            let moved = reference.get().and_then(|icon| moved.get(&icon));
            moved.map(|icon| *reference = (*icon).into()).is_some()
        });
    }
    Ok(names.repaired)
}

/// Gives an entry and all its earlier versions another identifier.
fn rename(entry: &mut Entry, uuid: Uuid) {
    entry.current.uuid = uuid;
    let history = entry.history.iter_mut();
    for version in history.flat_map(|history| &mut history.versions) {
        version.uuid = uuid;
    }
}

struct Names {
    /// All identifiers in use, and the one that means "none".
    taken: HashSet<Uuid>,
    is_unique: bool,
    /// The next number for objects that are equal in everything that counts
    /// here, by the hash of the first of them. Without it a million of them
    /// would be compared with each other.
    next: HashMap<[u8; 32], u64>,
    digester: Digester,
    repaired: Vec<Repaired>,
}

impl Names {
    fn new(database: &Database) -> Result<Self> {
        let groups = database.groups().map(|group| group.uuid);
        let entries = database.entries().map(Entry::uuid);
        let icons = database.meta.custom_icons.iter().flat_map(|all| &all.icons);
        let icons = icons.filter_map(|icon| icon.uuid);
        let mut taken = HashSet::new();
        let mut is_unique = true;
        for uuid in groups.chain(entries).chain(icons) {
            taken.try_reserve(2).map_err(out_of_memory)?;
            is_unique &= taken.insert(uuid);
        }
        taken.insert(Uuid::ZERO);
        Ok(Self {
            taken,
            is_unique,
            next: HashMap::new(),
            digester: Digester::default(),
            repaired: Vec::new(),
        })
    }

    /// The first 16 bytes of a hash over the kind, the old identifier, the
    /// checksum of the content and a number. The number starts at zero and
    /// goes up until the identifier is free. Objects that are equal get theirs
    /// in the order of the document.
    fn derive(&mut self, kind: ObjectKind, before: Uuid, checksum: Checksum) -> Result<Uuid> {
        let number_of_kind: u8 = match kind {
            ObjectKind::Group => 1,
            ObjectKind::Entry => 2,
            ObjectKind::Icon => 3,
        };
        let hash = |number: u64| {
            sha256(&[
                DOMAIN,
                &[number_of_kind],
                before.as_bytes(),
                checksum.as_bytes(),
                &number.to_le_bytes(),
            ])
        };
        let first = hash(0);
        self.next.try_reserve(1).map_err(out_of_memory)?;
        self.taken.try_reserve(1).map_err(out_of_memory)?;
        let next = self.next.entry(first).or_insert(0);
        loop {
            let number = *next;
            *next = next.saturating_add(1);
            let bytes = if number == 0 { first } else { hash(number) };
            let [uuid @ .., _, _, _, _, _, _, _, _, _, _, _, _, _, _, _, _] = bytes;
            let after = Uuid::from_bytes(uuid);
            if self.taken.insert(after) {
                push(
                    &mut self.repaired,
                    Repaired {
                        kind,
                        before,
                        after,
                    },
                )?;
                return Ok(after);
            }
        }
    }
}
