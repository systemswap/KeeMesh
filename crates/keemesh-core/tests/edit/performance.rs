//! How long changes take in databases of different sizes. A change in a
//! database that is four times as large takes about four times as long, and
//! never sixteen times. The limits leave room for a computer that is busy.

use std::time::{Duration, Instant};

use keemesh_core::{
    edit::{
        GroupProperties, add_entry, add_group, add_icon, change_entry, change_group, delete,
        delete_icons, delete_permanently, empty_recycle_bin, icon_uses, move_to, new_entry,
        remove_unused_icons, set_history_limits,
    },
    model::{Database, Entry, EntryVersion, Group, History, Times, Uuid},
    secret::SecretBytes,
};

use crate::example::{at, attachment, old_times};

fn numbered(kind: u8, number: usize) -> Uuid {
    let mut bytes = [kind; 16];
    bytes[..8].copy_from_slice(&number.to_le_bytes());
    Uuid::from_bytes(bytes)
}

/// Groups with 100 entries each, and in each entry five fields, an attachment
/// and three earlier versions.
fn database(entries: usize) -> Database {
    let mut database = Database::new(Group::with_uuid(numbered(0, 1)));
    let icon = SecretBytes::from(vec![1; 1000]);
    let icon = add_icon(&mut database, icon, "icon", at(-9000)).unwrap();
    for number in 0..entries {
        if number % 100 == 0 {
            let mut group = Group::with_uuid(numbered(1, number / 100));
            group.times = Some(old_times());
            database.root.groups.push(group);
        }
        let version = |modified: i64| {
            let mut version = EntryVersion::with_uuid(numbered(2, number));
            for (name, value) in [
                ("Title", format!("Example {number}")),
                ("UserName", "somebody@example.org".into()),
                ("Password", format!("invented {number} {modified}")),
                ("URL", "https://example.org/login".into()),
                ("Notes", "Some words about the entry.\n".repeat(4)),
            ] {
                version.set_field(name, value.into(), name == "Password");
            }
            version.set_attachment("file", attachment("content"));
            version.custom_icon = icon.into();
            version.times = Some(Times {
                last_modified: at(modified).into(),
                ..old_times()
            });
            version
        };
        let entry = Entry {
            current: version(-10),
            history: Some(History {
                versions: vec![version(-40), version(-30), version(-20)],
                ..History::default()
            }),
        };
        let group = database.root.groups.last_mut().unwrap();
        group.entries.push(entry);
    }
    database
}

/// The best of five runs of a change on fresh copies.
fn measure(database: &Database, change: &dyn Fn(&mut Database)) -> Duration {
    let run = |_| {
        let mut database = database.clone();
        let start = Instant::now();
        change(&mut database);
        start.elapsed()
    };
    (0..5).map(run).min().unwrap()
}

#[test]
#[ignore = "measures time; needs an optimised build"]
fn performance() {
    let last_group = |database: &Database| database.root.groups.last().unwrap().uuid;
    let last_entry = |database: &Database| {
        let group = database.root.groups.last().unwrap();
        group.entries.last().unwrap().uuid()
    };
    // Everything below one group, which then holds almost the whole database.
    let gather = |database: &mut Database| {
        let mut all = Group::with_uuid(numbered(3, 0));
        all.groups = core::mem::take(&mut database.root.groups);
        database.root.groups.push(all);
    };
    type Change<'a> = Box<dyn Fn(&mut Database) + 'a>;
    let changes: [(&str, Change<'_>); 12] = [
        (
            "change an entry",
            Box::new(|database| {
                let entry = last_entry(database);
                let mut version = database.entry(entry).unwrap().current.clone();
                version.set_field("Password", "new".into(), true);
                assert_eq!(change_entry(database, entry, version, at(0)), Ok(true));
            }),
        ),
        (
            "add an entry",
            Box::new(|database| {
                let group = last_group(database);
                let version = new_entry(database).unwrap();
                add_entry(database, group, version, at(0)).unwrap();
            }),
        ),
        (
            "change a group",
            Box::new(|database| {
                let group = last_group(database);
                let properties = GroupProperties::default();
                assert_eq!(change_group(database, group, &properties, at(0)), Ok(true));
            }),
        ),
        (
            "add a group",
            Box::new(|database| {
                let group = last_group(database);
                add_group(database, group, &GroupProperties::default(), at(0)).unwrap();
            }),
        ),
        (
            "move an entry",
            Box::new(|database| {
                let (entry, group) = (last_entry(database), database.root.groups[0].uuid);
                assert_eq!(move_to(database, entry, group, Some(0), at(0)), Ok(true));
            }),
        ),
        (
            "delete an entry",
            Box::new(|database| {
                let entry = last_entry(database);
                let _ = delete(database, entry, "Bin", at(0)).unwrap();
            }),
        ),
        (
            "delete an entry for good",
            Box::new(|database| {
                let entry = last_entry(database);
                delete_permanently(database, entry, at(0)).unwrap();
            }),
        ),
        (
            "delete everything for good",
            Box::new(|database| {
                gather(database);
                delete_permanently(database, numbered(3, 0), at(0)).unwrap();
            }),
        ),
        (
            "empty a full recycle bin",
            Box::new(|database| {
                gather(database);
                database.meta.recycle_bin = numbered(3, 0).into();
                assert!(empty_recycle_bin(database, at(0)).unwrap() > 1000);
            }),
        ),
        (
            "change the limits",
            Box::new(|database| {
                let removed = set_history_limits(database, Some(1), Some(1 << 20), at(0));
                assert_eq!(removed, 2 * database.entries().count());
            }),
        ),
        (
            "count the uses of icons",
            Box::new(|database| {
                assert_eq!(icon_uses(database).unwrap().len(), 1);
            }),
        ),
        (
            "delete an icon",
            Box::new(|database| {
                let icon = icon_uses(database).unwrap().into_keys().next().unwrap();
                delete_icons(database, &[icon], None, at(0)).unwrap();
            }),
        ),
    ];
    let (small, large) = (database(10_000), database(40_000));
    for (name, change) in changes {
        let (small, large) = (measure(&small, &change), measure(&large, &change));
        println!("{name}: {small:?} with 10,000 entries, {large:?} with 40,000");
        let most = small * 12 + Duration::from_millis(5);
        assert!(large < most, "{name} takes too long in a large database");
        assert!(small < Duration::from_secs(1));
    }
}

/// The same for a single entry and a list of icons that are as large as only
/// a file made to do harm has them.
#[test]
#[ignore = "measures time; needs an optimised build"]
fn performance_with_unusual_content() {
    let entry = numbered(2, 0);
    let unusual = |count: usize| {
        let mut database = database(1);
        let current = &mut database.entry_mut(entry).unwrap().current;
        for number in 0..count {
            // Every name twice, with a character that only an encrypted value
            // can hold.
            let mut field = current.fields[0].clone();
            field.name = format!("\u{B}{}", number / 2).into();
            current.fields.push(field);
        }
        let current = current.clone();
        let history = database.entry_mut(entry).unwrap().history.as_mut().unwrap();
        history.versions = vec![EntryVersion::with_uuid(entry); count];
        let icons = database.meta.custom_icons.as_mut().unwrap();
        for number in 0..count {
            let mut icon = icons.icons[0].clone();
            icon.uuid = Some(numbered(4, number));
            icons.icons.push(icon);
        }
        (database, current)
    };
    let ((small, small_version), (large, large_version)) = (unusual(10_000), unusual(40_000));
    let change = |version: &EntryVersion, database: &mut Database| {
        let mut version = version.clone();
        version.set_tags(&["new"]).unwrap();
        assert_eq!(change_entry(database, entry, version, at(0)), Ok(true));
    };
    let remove = |database: &mut Database| {
        assert!(remove_unused_icons(database, at(0)).unwrap() >= 10_000);
    };
    for (name, small, large) in [
        (
            "change an unusual entry",
            measure(&small, &|database| change(&small_version, database)),
            measure(&large, &|database| change(&large_version, database)),
        ),
        (
            "remove unused icons",
            measure(&small, &remove),
            measure(&large, &remove),
        ),
    ] {
        println!("{name}: {small:?} and {large:?} with four times as much");
        assert!(large < small * 12 + Duration::from_millis(5), "{name}");
    }
}
