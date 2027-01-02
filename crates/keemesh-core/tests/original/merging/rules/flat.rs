//! A database as a list of its objects.

use std::collections::BTreeMap;

use keemesh_core::model::{CustomIcon, Database, DeletedObject, Entry, Group, Uuid};

/// An object with the group in which it is.
#[derive(Clone)]
pub(super) struct Placed<T> {
    pub(super) object: T,
    pub(super) parent: Option<Uuid>,
}

/// A database whose objects are found by their identifiers. The groups are
/// without the objects in them.
pub(super) struct Flat {
    pub(super) rest: Database,
    pub(super) groups: BTreeMap<Uuid, Placed<Group>>,
    pub(super) entries: BTreeMap<Uuid, Placed<Entry>>,
    pub(super) icons: BTreeMap<Uuid, CustomIcon>,
    pub(super) records: BTreeMap<Uuid, DeletedObject>,
}

impl Flat {
    pub(super) fn new(database: &Database) -> Self {
        let mut rest = database.clone();
        let mut groups = BTreeMap::new();
        let mut entries = BTreeMap::new();
        let mut open = vec![(rest.root.clone(), None)];
        while let Some((mut group, parent)) = open.pop() {
            let own = Some(group.uuid);
            for object in std::mem::take(&mut group.entries) {
                let parent = own;
                entries.insert(object.uuid(), Placed { object, parent });
            }
            open.extend(
                std::mem::take(&mut group.groups)
                    .into_iter()
                    .map(|inner| (inner, own)),
            );
            let object = group;
            groups.insert(object.uuid, Placed { object, parent });
        }
        let icons = rest.meta.custom_icons.iter_mut();
        let icons = icons.flat_map(|all| std::mem::take(&mut all.icons));
        let icons = icons.map(|icon| (icon.uuid.unwrap(), icon)).collect();
        let records = rest.deleted_objects.iter_mut();
        let records = records.flat_map(|all| std::mem::take(&mut all.objects));
        let mut newest: BTreeMap<Uuid, DeletedObject> = BTreeMap::new();
        for record in records {
            let known = newest.entry(record.uuid).or_insert_with(|| record.clone());
            if record.deleted.get() > known.deleted.get() {
                *known = record;
            }
        }
        Self {
            rest,
            groups,
            entries,
            icons,
            records: newest,
        }
    }

    /// Everything in its place, in the order of the identifiers.
    pub(super) fn into_database(self) -> Database {
        let mut inner: BTreeMap<Option<Uuid>, (Vec<Group>, Vec<Entry>)> = BTreeMap::new();
        for (_, Placed { object, parent }) in self.entries {
            inner.entry(parent).or_default().1.push(object);
        }
        for (_, Placed { object, parent }) in self.groups {
            inner.entry(parent).or_default().0.push(object);
        }
        fn fill(group: &mut Group, inner: &mut BTreeMap<Option<Uuid>, (Vec<Group>, Vec<Entry>)>) {
            (group.groups, group.entries) = inner.remove(&Some(group.uuid)).unwrap_or_default();
            for group in &mut group.groups {
                fill(group, inner);
            }
        }
        let mut database = self.rest;
        let (mut roots, _) = inner.remove(&None).unwrap();
        database.root = roots.pop().unwrap();
        fill(&mut database.root, &mut inner);
        assert!(
            roots.is_empty() && inner.is_empty(),
            "not everything has a place"
        );
        if !self.icons.is_empty() {
            let icons = database.meta.custom_icons.get_or_insert_default();
            icons.icons = self.icons.into_values().collect();
        }
        if !self.records.is_empty() {
            let records = database.deleted_objects.get_or_insert_default();
            records.objects = self.records.into_values().collect();
        }
        database
    }
}
