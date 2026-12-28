//! All groups and entries of a database one by one, to compare them.

use std::collections::{BTreeMap, BTreeSet};

use keemesh_core::model::{Database, Entry, Group, Times, Uuid, Value};

/// The deepest tree that can be read again.
pub(crate) const DEEPEST: usize = 127;

/// A group without what is in it, or an entry, and the group above.
#[derive(Clone, PartialEq)]
pub(crate) enum Object {
    Group(Box<Group>),
    Entry(Box<Entry>),
}

impl Object {
    pub(crate) fn times(&self) -> Option<&Times> {
        match self {
            Object::Group(group) => group.times.as_ref(),
            Object::Entry(entry) => entry.current.times.as_ref(),
        }
    }

    pub(crate) fn times_mut(&mut self) -> &mut Option<Times> {
        match self {
            Object::Group(group) => &mut group.times,
            Object::Entry(entry) => &mut entry.current.times,
        }
    }

    pub(crate) fn previous_parent_mut(&mut self) -> &mut Value<Uuid> {
        match self {
            Object::Group(group) => &mut group.previous_parent,
            Object::Entry(entry) => &mut entry.current.previous_parent,
        }
    }
}

/// All objects of a database by identifier.
pub(crate) struct Objects {
    pub(crate) objects: BTreeMap<Uuid, Object>,
    /// The group above each of them.
    pub(crate) parents: BTreeMap<Uuid, Uuid>,
    /// The groups and the entries in each group, in their order.
    pub(crate) children: BTreeMap<Uuid, [Vec<Uuid>; 2]>,
}

impl Objects {
    pub(crate) fn of(database: &Database) -> Objects {
        let mut all = Objects {
            objects: BTreeMap::new(),
            parents: BTreeMap::new(),
            children: BTreeMap::new(),
        };
        all.add(&database.root, 1);
        let icons = database.meta.custom_icons.iter().flat_map(|all| &all.icons);
        let icons: BTreeSet<Uuid> = icons.map(|icon| icon.uuid.unwrap()).collect();
        assert!(icons.iter().all(|icon| !all.objects.contains_key(icon)));
        all
    }

    fn add(&mut self, group: &Group, depth: usize) {
        assert!(depth <= DEEPEST);
        let mut shell = Group::with_uuid(group.uuid);
        shell.clone_from(group);
        let (entries, groups) = (
            core::mem::take(&mut shell.entries),
            core::mem::take(&mut shell.groups),
        );
        let children = [
            groups.iter().map(|group| group.uuid).collect(),
            entries.iter().map(Entry::uuid).collect(),
        ];
        self.children.insert(group.uuid, children);
        let twice = self
            .objects
            .insert(group.uuid, Object::Group(Box::new(shell)));
        assert!(twice.is_none(), "an identifier that occurs twice");
        for entry in entries {
            let uuid = entry.uuid();
            self.parents.insert(uuid, group.uuid);
            let twice = self.objects.insert(uuid, Object::Entry(Box::new(entry)));
            assert!(twice.is_none(), "an identifier that occurs twice");
        }
        for inner in &groups {
            self.parents.insert(inner.uuid, group.uuid);
            self.add(inner, depth + 1);
        }
    }
}
