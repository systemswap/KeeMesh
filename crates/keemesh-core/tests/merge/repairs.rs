//! Databases that cannot be merged, and making identifiers unique.

use std::collections::BTreeSet;

use keemesh_core::{
    Error,
    merge::{MergeProblem, ObjectKind, Repaired, checksum, merge, repair},
    model::{CustomIcon, CustomIcons, Database, Entry, Group, Uuid},
};

use crate::{
    checks::{merged, with},
    example::{database, entry, group, uuid, with_repeated_identifier},
};

fn problem(local: &Database, remote: &Database) -> Option<MergeProblem> {
    let result = |local, remote| match merge(local, remote) {
        Ok(_) => None,
        Err(Error::Merge(problem)) => Some(problem),
        Err(other) => panic!("{other}"),
    };
    let problem = result(local, remote);
    assert_eq!(result(remote, local), problem);
    problem
}

#[test]
fn versions_that_cannot_be_merged() {
    let database = database();
    assert_eq!(problem(&database, &database), None);
    let other = Database::new(group(9, &[10], Vec::new()));
    let different = Some(MergeProblem::DifferentDatabases);
    assert_eq!(problem(&database, &other), different);

    let repeated = Some(MergeProblem::RepeatedIdentifier);
    assert_eq!(problem(&database, &with_repeated_identifier()), repeated);
    let same_groups = with(|own| own.group_mut(uuid(5)).unwrap().uuid = uuid(3));
    assert_eq!(problem(&database, &same_groups), repeated);
    let like_group = with(|own| own.entry_mut(uuid(40)).unwrap().current.uuid = uuid(3));
    assert_eq!(problem(&database, &like_group), repeated);
    let with_icons = |icons: &[u8]| {
        with(|own| {
            own.meta.custom_icons = Some(CustomIcons {
                icons: icons.iter().map(|number| icon(*number)).collect(),
                ..CustomIcons::default()
            });
        })
    };
    assert_eq!(problem(&database, &with_icons(&[99, 99])), repeated);
    assert_eq!(problem(&database, &with_icons(&[10])), repeated);

    // Unique on each side, but not the same kind of object.
    let mixed = Some(MergeProblem::MixedKinds);
    let entry_5 = with(|own| {
        own.root.groups.retain(|group| group.uuid != uuid(5));
        own.root.entries.push(entry(5));
    });
    assert_eq!(problem(&database, &entry_5), mixed);
    let entry_99 = with(|own| own.root.entries.push(entry(99)));
    assert_eq!(problem(&with_icons(&[99]), &entry_99), mixed);
}

fn icon(number: u8) -> CustomIcon {
    CustomIcon {
        uuid: Some(uuid(number)),
        ..CustomIcon::default()
    }
}

/// Every identifier in the document, also those of icons.
fn identifiers(database: &Database) -> Vec<Uuid> {
    let groups = database.groups().map(|group| group.uuid);
    let entries = database.entries().map(Entry::uuid);
    let icons = database.meta.custom_icons.iter().flat_map(|all| &all.icons);
    let icons = icons.filter_map(|icon| icon.uuid);
    groups.chain(entries).chain(icons).collect()
}

fn assert_unique(database: &Database) {
    let all = identifiers(database);
    assert_eq!(all.iter().collect::<BTreeSet<_>>().len(), all.len());
}

#[test]
fn nothing_is_done_to_a_database_that_is_in_order() {
    let mut database = database();
    assert_eq!(repair(&mut database), Ok(Vec::new()));
    assert!(database == self::database());
}

/// The first object of the document keeps its identifier. The other one gets
/// a new one with its whole history, and nothing else changes.
#[test]
fn repeated_identifiers_become_unique() {
    let mut database = with_repeated_identifier();
    let before = database.clone();
    let repaired = repair(&mut database).unwrap();
    let [
        Repaired {
            kind,
            before: old,
            after,
        },
    ] = repaired[..]
    else {
        panic!("{repaired:?}");
    };
    assert_eq!((kind, old), (ObjectKind::Entry, uuid(21)));
    assert_unique(&database);
    let renamed = database.entry(after).unwrap();
    assert!(renamed.versions().all(|version| version.uuid == after));
    assert_eq!(renamed.current.title(), "Example 40");
    assert_eq!(
        database.entry(uuid(21)).unwrap().current.title(),
        "Example 21"
    );
    let count = |database: &Database| database.entries().count();
    assert_eq!(count(&database), count(&before));
    // It can be merged now, and it did not count as changed.
    assert_eq!(merged(&database, &database).log, Default::default());
    assert_eq!(
        renamed.current.times,
        before.entries().last().unwrap().current.times
    );
    assert!(checksum(&renamed.current) == checksum(&before.entries().last().unwrap().current));
}

/// Two devices repair the same file on their own. The next merge must not
/// have the objects twice.
#[test]
fn devices_choose_the_same_identifiers() {
    let make = || {
        with(|own| {
            own.group_mut(uuid(5)).unwrap().uuid = uuid(3);
            own.entry_mut(uuid(40)).unwrap().current.uuid = uuid(3);
            own.root.entries.push(entry(12));
            own.root.entries.push(entry(12));
            own.meta.custom_icons = Some(CustomIcons {
                icons: [90, 90, 90, 10].map(icon).to_vec(),
                ..CustomIcons::default()
            });
        })
    };
    let (mut one, mut other) = (make(), make());
    let repaired = repair(&mut one).unwrap();
    assert_eq!(repair(&mut other), Ok(repaired.clone()));
    assert!(one == other);
    assert_unique(&one);
    // Two groups and entries like the group 3, two like the entry 12, two
    // icons 90 and the one like the entry 10.
    assert_eq!(repaired.len(), 7);
    let kinds = |kind| repaired.iter().filter(|one| one.kind == kind).count();
    let kinds = [ObjectKind::Group, ObjectKind::Entry, ObjectKind::Icon].map(kinds);
    assert_eq!(kinds, [1, 3, 3]);
    let merged = merged(&one, &other);
    assert!(merged.local.is_empty() && merged.database == one);
}

/// An object gets the same identifier wherever it is in the document: a program
/// can have sorted the entries on one device.
#[test]
fn the_content_decides_about_the_new_identifier() {
    let titled = |title: &str| {
        let mut entry = entry(12);
        entry.current.set_field("Title", title.into(), false);
        entry
    };
    let new_identifiers = |titles: [&str; 2]| {
        let mut database = with(|own| own.root.entries.extend(titles.map(titled)));
        repair(&mut database).unwrap();
        titles.map(|title| {
            let mut entries = database.entries();
            entries
                .find(|entry| entry.current.title() == title)
                .unwrap()
                .uuid()
        })
    };
    let [one, two] = new_identifiers(["One", "Two"]);
    assert_eq!(new_identifiers(["Two", "One"]), [two, one]);
}

/// Of several icons with one identifier the last one is shown, so it keeps the
/// identifier. If an entry has it as well, the icon gets another one, and what
/// showed it still does.
#[test]
fn icons_with_repeated_identifiers() {
    let named = |number: u8, name: &str| CustomIcon {
        name: Some(name.into()),
        ..icon(number)
    };
    let mut database = with(|own| {
        own.meta.custom_icons = Some(CustomIcons {
            icons: vec![named(90, "first"), named(90, "last"), named(10, "entry")],
            ..CustomIcons::default()
        });
        own.entry_mut(uuid(11)).unwrap().current.custom_icon = uuid(90).into();
        own.entry_mut(uuid(12)).unwrap().current.custom_icon = uuid(10).into();
        own.group_mut(uuid(2)).unwrap().custom_icon = uuid(10).into();
    });
    let shown = |database: &Database, icon: Option<Uuid>| {
        let icon = database.meta.custom_icon(icon.unwrap()).unwrap();
        icon.name.as_ref().unwrap().expose().to_owned()
    };
    assert_eq!(repair(&mut database).unwrap().len(), 2);
    assert_unique(&database);
    let icon_of = |number| {
        let entry = database.entry(uuid(number)).unwrap();
        entry.current.custom_icon()
    };
    assert_eq!(shown(&database, icon_of(11)), "last");
    assert_eq!(icon_of(11), Some(uuid(90)));
    assert_eq!(shown(&database, icon_of(12)), "entry");
    let group: &Group = database.group(uuid(2)).unwrap();
    assert_eq!(shown(&database, group.custom_icon()), "entry");
    assert_ne!(group.custom_icon(), Some(uuid(10)));
}
