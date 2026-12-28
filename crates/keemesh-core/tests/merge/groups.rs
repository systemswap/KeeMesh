//! What happens to the entries when a group gets another name or icon
//! (SYNC-15, SYNC-16).

use std::collections::BTreeMap;

use keemesh_core::{
    edit::{GroupProperties, add_entry, add_icon, change_entry, change_group, move_to},
    model::{Database, Entry, EntryVersion, Uuid},
    secret::SecretBytes,
};

use crate::{
    checks::{merged, with},
    example::{at, current, database, reopened, uuid},
};

/// The group that is changed. The entries 20 and 21 are in it, and the group 3
/// with the entry 30.
const GROUP: u8 = 2;

/// What one device does with the group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Look {
    Name,
    BuiltInIcon,
    CustomIcon,
}

impl Look {
    const ALL: [Self; 3] = [Self::Name, Self::BuiltInIcon, Self::CustomIcon];

    fn give(self, database: &mut Database, now: i64) {
        let mut properties = properties(database);
        match self {
            Self::Name => properties.name = "Another name".into(),
            Self::BuiltInIcon => properties.icon = 40,
            Self::CustomIcon => {
                let image = SecretBytes::from(b"invented image".to_vec());
                let icon = add_icon(database, image, "", at(now)).unwrap();
                properties.custom_icon = Some(icon);
            }
        }
        let changed = change_group(database, uuid(GROUP), &properties, at(now));
        assert_eq!(changed, Ok(true));
    }
}

fn properties(database: &Database) -> GroupProperties {
    GroupProperties::of(database.group(uuid(GROUP)).unwrap()).unwrap()
}

/// What another device does with the entries in the meantime.
#[derive(Debug, Clone, Copy)]
enum Work {
    Nothing,
    ChangeAnEntry,
    AddAnEntry,
    MoveAnEntryInto,
    MoveAnEntryAway,
    ChangeAnEntryFurtherDown,
}

impl Work {
    const ALL: [Self; 6] = [
        Self::Nothing,
        Self::ChangeAnEntry,
        Self::AddAnEntry,
        Self::MoveAnEntryInto,
        Self::MoveAnEntryAway,
        Self::ChangeAnEntryFurtherDown,
    ];

    fn on(self, database: &mut Database, now: i64) {
        let mut change = |entry: u8| {
            let mut version = current(database, entry).clone();
            version.set_field("Password", "another invented one".into(), true);
            let changed = change_entry(database, uuid(entry), version, at(now));
            assert_eq!(changed, Ok(true));
        };
        match self {
            Self::Nothing => {}
            Self::ChangeAnEntry => change(20),
            Self::ChangeAnEntryFurtherDown => change(30),
            Self::AddAnEntry => {
                let mut version = EntryVersion::with_uuid(uuid(22));
                version.set_field("Title", "Example 22".into(), false);
                add_entry(database, uuid(GROUP), version, at(now)).unwrap();
            }
            Self::MoveAnEntryInto => {
                assert_eq!(
                    move_to(database, uuid(40), uuid(GROUP), None, at(now)),
                    Ok(true)
                );
            }
            Self::MoveAnEntryAway => {
                assert_eq!(
                    move_to(database, uuid(20), uuid(5), None, at(now)),
                    Ok(true)
                );
            }
        }
    }
}

/// Every entry with its earlier versions, and the group in which it is.
fn entries(database: &Database) -> BTreeMap<Uuid, (Uuid, Entry)> {
    let entries = database.groups().flat_map(|group| {
        let entries = group.entries.iter();
        entries.map(|entry| (entry.uuid(), (group.uuid, entry.clone())))
    });
    entries.collect()
}

/// A new name or icon belongs to the group alone.
#[test]
fn a_group_with_a_new_look_keeps_its_entries() {
    for look in Look::ALL {
        let changed = with(|own| look.give(own, 10));
        assert!(entries(&changed) == entries(&database()), "{look:?}");
        assert!(entries(&reopened(&changed)) == entries(&reopened(&database())));
    }
}

/// Whichever of the two devices was the last one: the group has its new look,
/// and every entry is as the other device has left it.
#[test]
fn a_group_with_a_new_look_meets_other_entries() {
    for look in Look::ALL {
        for work in Work::ALL {
            for (first, second) in [(10, 20), (20, 10), (10, 10)] {
                let what = format!("{look:?} at {first}, {work:?} at {second}");
                let group = with(|own| look.give(own, first));
                let others = with(|own| work.on(own, second));
                let merged = merged(&group, &others);
                let result = reopened(&merged.database);
                assert!(entries(&result) == entries(&reopened(&others)), "{what}");
                assert!(properties(&result) == properties(&group), "{what}");
                assert_eq!(merged.log, keemesh_core::merge::Log::default(), "{what}");
            }
        }
    }
}

/// Both devices change the group, and one of them its entries as well. The
/// newer look counts, and no entry depends on which one that is.
#[test]
fn two_new_looks_and_other_entries() {
    for (first, second) in [(10, 20), (20, 10)] {
        for work in Work::ALL {
            let group = with(|own| Look::Name.give(own, first));
            let others = with(|own| {
                work.on(own, 5);
                Look::CustomIcon.give(own, second);
            });
            let merged = merged(&group, &others).database;
            let what = format!("{work:?}, {first} and {second}");
            assert!(entries(&merged) == entries(&others), "{what}");
            let newer = if first > second { &group } else { &others };
            assert!(properties(&merged) == properties(newer), "{what}");
        }
    }
}
