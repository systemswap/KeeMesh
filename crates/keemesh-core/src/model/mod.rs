//! The content of a database.
//!
//! The types follow the format, so that everything a file can contain has a
//! place (KDBX-05). They know nothing about how a file is written and
//! nothing about the user interface.
//!
//! # What is absent stays absent
//!
//! Most parts of a database are optional in the format. The fields of the
//! types say whether the file contains them: texts and lists are [`Option`],
//! all other values are [`Value`]. The accessors with the same names give
//! what a program uses in their place, which are the defaults of the original
//! (KDBX-12). What this program has no name for is kept in [`Unknown`], at
//! the object where it was found.
//!
//! # Secrets
//!
//! Every text of a database can be a secret, not only the passwords. All
//! texts are therefore [`SharedText`](crate::secret::SharedText): copies share
//! the memory, the memory is overwritten when the last copy is released, and
//! the debug output shows nothing of it. The same holds for the contents of
//! attachments and icons.

mod colour;
mod copying;
mod custom_data;
mod entry;
mod group;
mod meta;
mod places;
mod tags;
mod time;
mod times;
mod unknown;
mod uuid;
mod value;

pub use colour::Colour;
pub use custom_data::{CustomData, CustomDataItem};
pub use entry::{
    Association, AttachedFile, AutoType, Entry, EntryVersion, Field, History, field_name,
};
pub use group::{Group, Inheritable};
pub use meta::{CustomIcon, CustomIcons, MemoryProtection, Meta};
pub use time::{CalendarTime, Time};
pub use times::Times;
pub use unknown::Unknown;
pub(crate) use unknown::{Attribute, Attributes, NOTHING, Part};
pub use uuid::Uuid;
pub use value::Value;

use core::{convert::Infallible, slice};

/// A database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Database {
    /// What the database says about itself.
    pub meta: Meta,
    /// The topmost group with everything in it.
    pub root: Group,
    /// Objects that were deleted for good. A merge needs them to tell a
    /// deleted object from a new one. `None` if the file has no such list.
    pub deleted_objects: Option<DeletedObjects>,
    /// What else the file contains beside the topmost group.
    pub root_unknown: Unknown,
    /// What else the file contains at its top level.
    pub unknown: Unknown,
}

/// The list of deleted objects.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeletedObjects {
    /// The objects in the order of the file.
    pub objects: Vec<DeletedObject>,
    /// What else the file contains here.
    pub unknown: Unknown,
}

/// An object that was deleted for good.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct DeletedObject {
    /// The identifier of the object.
    pub uuid: Uuid,
    /// When it was deleted.
    pub deleted: Value<Time>,
    /// What else the file contains here.
    pub unknown: Unknown,
}

impl DeletedObject {
    /// A copy that reports a lack of memory, unlike [`Clone::clone`].
    pub(crate) fn copy(&self) -> crate::error::Result<Self> {
        Ok(Self {
            uuid: self.uuid,
            deleted: self.deleted.clone(),
            unknown: self.unknown.copy()?,
        })
    }
}

impl Database {
    /// A database with this group and no settings.
    #[must_use]
    pub fn new(root: Group) -> Self {
        Self {
            meta: Meta::default(),
            root,
            deleted_objects: None,
            root_unknown: Unknown::default(),
            unknown: Unknown::default(),
        }
    }

    /// All groups, each one before the groups in it.
    #[must_use]
    pub fn groups(&self) -> Groups<'_> {
        Groups {
            open: vec![slice::from_ref(&self.root).iter()],
        }
    }

    /// All entries, in the order of [`Database::groups`].
    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.groups().flat_map(|group| &group.entries)
    }

    /// The group with this identifier.
    #[must_use]
    pub fn group(&self, uuid: Uuid) -> Option<&Group> {
        self.groups().find(|group| group.uuid == uuid)
    }

    /// The group with this identifier, to be changed.
    #[must_use]
    pub fn group_mut(&mut self, uuid: Uuid) -> Option<&mut Group> {
        let mut open = vec![slice::from_mut(&mut self.root).iter_mut()];
        while let Some(inner) = open.last_mut() {
            let Some(group) = inner.next() else {
                open.pop();
                continue;
            };
            if group.uuid == uuid {
                return Some(group);
            }
            open.push(group.groups.iter_mut());
        }
        None
    }

    /// The entry with this identifier.
    #[must_use]
    pub fn entry(&self, uuid: Uuid) -> Option<&Entry> {
        self.entries().find(|entry| entry.uuid() == uuid)
    }

    /// The entry with this identifier, to be changed.
    #[must_use]
    pub fn entry_mut(&mut self, uuid: Uuid) -> Option<&mut Entry> {
        let mut open = vec![slice::from_mut(&mut self.root).iter_mut()];
        while let Some(inner) = open.last_mut() {
            let Some(group) = inner.next() else {
                open.pop();
                continue;
            };
            for entry in &mut group.entries {
                if entry.uuid() == uuid {
                    return Some(entry);
                }
            }
            open.push(group.groups.iter_mut());
        }
        None
    }

    /// Calls `change` for every group, in the order of [`Database::groups`].
    /// The first error ends it.
    ///
    /// # Errors
    ///
    /// Those of `change`.
    pub(crate) fn try_change_groups<E>(
        &mut self,
        mut change: impl FnMut(&mut Group) -> core::result::Result<(), E>,
    ) -> core::result::Result<(), E> {
        let mut open = vec![slice::from_mut(&mut self.root).iter_mut()];
        while let Some(inner) = open.last_mut() {
            let Some(group) = inner.next() else {
                open.pop();
                continue;
            };
            change(group)?;
            open.push(group.groups.iter_mut());
        }
        Ok(())
    }

    /// Calls `change` for every group, in the order of [`Database::groups`].
    pub(crate) fn change_groups(&mut self, mut change: impl FnMut(&mut Group)) {
        let Ok(()) = self.try_change_groups(|group| {
            change(group);
            Ok::<_, Infallible>(())
        });
    }

    /// Calls `change` for every version of every entry.
    pub(crate) fn change_versions(&mut self, mut change: impl FnMut(&mut EntryVersion)) {
        self.change_groups(|group| {
            for entry in &mut group.entries {
                change(&mut entry.current);
                let history = entry.history.iter_mut();
                history
                    .flat_map(|history| &mut history.versions)
                    .for_each(&mut change);
            }
        });
    }

    /// Whether a field is protected: because it is marked itself, or because
    /// it is a standard field and the settings of the database ask for it.
    #[must_use]
    pub fn is_protected(&self, field: &Field) -> bool {
        field.protected || self.meta.protects(field.name.expose())
    }
}

/// All groups of a database, see [`Database::groups`].
///
/// It keeps a place in each group on the way to the present one, so the depth
/// of the tree costs no stack. It has no list of the groups that are still to
/// come: a group can have millions, and there is no way to report that there is
/// no memory for them.
#[derive(Debug, Clone)]
pub struct Groups<'a> {
    open: Vec<slice::Iter<'a, Group>>,
}

impl<'a> Iterator for Groups<'a> {
    type Item = &'a Group;

    fn next(&mut self) -> Option<&'a Group> {
        while let Some(inner) = self.open.last_mut() {
            if let Some(group) = inner.next() {
                self.open.push(group.groups.iter());
                return Some(group);
            }
            self.open.pop();
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uuid(number: u8) -> Uuid {
        Uuid::from_bytes([number; 16])
    }

    /// 1 with the entry 10, in it 2 with 20 and 3; 3 with 30; beside them 4.
    fn database() -> Database {
        let group = |number: u8, entries: &[u8], groups: Vec<Group>| Group {
            entries: entries
                .iter()
                .map(|number| Entry::with_uuid(uuid(*number)))
                .collect(),
            groups,
            ..Group::with_uuid(uuid(number))
        };
        Database::new(group(
            1,
            &[10],
            vec![
                group(2, &[20], vec![group(3, &[30], Vec::new())]),
                group(4, &[], Vec::new()),
            ],
        ))
    }

    #[test]
    fn groups_and_entries_come_in_the_order_of_the_tree() {
        let database = database();
        let groups: Vec<Uuid> = database.groups().map(|group| group.uuid).collect();
        assert_eq!(groups, [1, 2, 3, 4].map(uuid));
        let entries: Vec<Uuid> = database.entries().map(Entry::uuid).collect();
        assert_eq!(entries, [10, 20, 30].map(uuid));
        let (mut groups, mut database) = (Vec::new(), database);
        database.change_groups(|group| groups.push(group.uuid));
        assert_eq!(groups, [1, 2, 3, 4].map(uuid));
    }

    /// A list of the groups that are still to come would need memory that
    /// depends on the file.
    #[test]
    fn going_through_the_groups_takes_no_list_of_them() {
        let mut database = database();
        database.root.groups[0].groups = vec![Group::with_uuid(uuid(5)); 1000];
        let mut groups = database.groups();
        let mut count = 0;
        while groups.next().is_some() {
            count += 1;
            assert!(groups.open.len() <= 4);
        }
        assert_eq!(count, 1003);
    }

    #[test]
    fn objects_are_found_by_their_identifier() {
        let mut database = database();
        assert_eq!(database.group(uuid(3)).unwrap().uuid, uuid(3));
        assert!(database.group(uuid(30)).is_none());
        assert_eq!(database.entry(uuid(30)).unwrap().uuid(), uuid(30));
        assert!(database.entry(uuid(3)).is_none());

        database.group_mut(uuid(4)).unwrap().name = Some("changed".into());
        assert_eq!(database.group(uuid(4)).unwrap().name(), "changed");
        assert!(database.group_mut(uuid(9)).is_none());
        let entry = database.entry_mut(uuid(20)).unwrap();
        entry.current.set_field("Title", "changed".into(), false);
        assert_eq!(database.entry(uuid(20)).unwrap().current.title(), "changed");
        assert!(database.entry_mut(uuid(9)).is_none());
    }

    #[test]
    fn a_field_is_protected_by_its_mark_or_by_the_settings() {
        let mut database = database();
        let field = |name: &str, protected| Field {
            name: name.into(),
            protected,
            ..Field::default()
        };
        assert!(database.is_protected(&field("Password", false)));
        assert!(!database.is_protected(&field("Notes", false)));
        assert!(database.is_protected(&field("Notes", true)));
        assert!(database.is_protected(&field("Other", true)));
        database.meta.memory_protection = Some(MemoryProtection {
            password: false.into(),
            ..MemoryProtection::default()
        });
        assert!(!database.is_protected(&field("Password", false)));
    }

    /// Everything in a database can be a secret, so nothing readable is in
    /// the debug output.
    #[test]
    fn debug_output_shows_no_text() {
        let mut database = database();
        let text = || Some("some-secret".into());
        database.meta.name = text();
        database.meta.colour = Some(Colour::from(crate::secret::SharedText::from("some-secret")));
        database.root.name = text();
        database.root.tags = text();
        database.root.icon = Value::Unreadable("some-secret".into());
        let entry = &mut database.root.entries[0].current;
        entry.set_field("some-secret", "some-secret".into(), false);
        let shown = format!("{database:?} {database:#?}");
        assert!(!shown.contains("some-secret"), "{shown}");
    }
}
