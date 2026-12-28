//! Merging two versions of a database. A file can hold millions of small
//! objects, and the merge copies most of the lists.

use keemesh_core::{
    merge::{merge, repair},
    model::{
        CustomIcon, CustomIcons, Database, DeletedObject, DeletedObjects, Entry, EntryVersion,
        Field, Group, History, Time, Times, Unknown, Uuid,
    },
    secret::SharedText,
};

use crate::{Work, assert_says, code};

fn numbered(number: u128) -> Uuid {
    Uuid::from_bytes(number.to_le_bytes())
}

fn at(seconds: i64) -> Time {
    Time::from_seconds(63_900_000_000 + seconds)
}

fn changed_at(seconds: i64) -> Option<Times> {
    Some(Times {
        last_modified: at(seconds).into(),
        ..Times::default()
    })
}

fn version(seconds: i64) -> EntryVersion {
    let mut version = EntryVersion::with_uuid(numbered(2));
    version.times = changed_at(seconds);
    version
}

/// A database with one entry with this history and no limits for it.
fn with_history(current: EntryVersion, versions: Vec<EntryVersion>) -> Database {
    let mut root = Group::with_uuid(numbered(1));
    root.entries.push(Entry {
        current,
        history: Some(History {
            versions,
            ..History::default()
        }),
    });
    let mut database = Database::new(root);
    database.meta.history_max_items = (-1).into();
    database.meta.history_max_size = (-1).into();
    database
}

fn merging(local: Database, remote: Database) -> Work {
    Box::new(move || code(merge(&local, &remote)).into())
}

/// Every version is different, so the merged history has all of them.
#[test]
fn very_many_earlier_versions() {
    let prepare = || {
        let versions = |first: i64| (first..first + 200_000).map(version).collect();
        let local = with_history(version(900_000), versions(0));
        let remote = with_history(version(900_001), versions(400_000));
        merging(local, remote)
    };
    let test = "merging::very_many_earlier_versions";
    assert_says(test, prepare, "out-of-memory");
}

/// A version with a very long list, on both sides another one.
#[test]
fn an_entry_with_very_many_fields() {
    let prepare = || {
        let with_fields = |seconds: i64| {
            let mut version = version(seconds);
            let (name, value) = (SharedText::from("name"), SharedText::from("value"));
            let field = |number: u32| Field {
                name: name.clone(),
                value: value.clone(),
                protected: number % 2 == 0,
                unknown: Unknown::default(),
            };
            version.fields = (0..2_000_000).map(field).collect();
            with_history(version, Vec::new())
        };
        merging(with_fields(1), with_fields(2))
    };
    let test = "merging::an_entry_with_very_many_fields";
    assert_says(test, prepare, "out-of-memory");
}

/// The records of both sides.
#[test]
fn very_many_records_of_deletions() {
    let prepare = || {
        let with_records = |first: u128| {
            let record = |number: u128| DeletedObject {
                uuid: numbered(number),
                deleted: at(1).into(),
                unknown: Unknown::default(),
            };
            let mut database = with_history(version(1), Vec::new());
            database.deleted_objects = Some(DeletedObjects {
                objects: (first..first + 1_000_000).map(record).collect(),
                ..DeletedObjects::default()
            });
            database
        };
        merging(with_records(1 << 40), with_records(1 << 60))
    };
    let test = "merging::very_many_records_of_deletions";
    assert_says(test, prepare, "out-of-memory");
}

/// Groups that are only in one of the two versions.
#[test]
fn very_many_groups() {
    let prepare = || {
        let with_groups = |first: u128| {
            let mut database = with_history(version(1), Vec::new());
            let groups = (first..first + 200_000).map(|number| Group::with_uuid(numbered(number)));
            database.root.groups = groups.collect();
            database
        };
        merging(with_groups(1 << 40), with_groups(1 << 60))
    };
    assert_says("merging::very_many_groups", prepare, "out-of-memory");
}

/// A usual database fits into the memory that every case gets.
#[test]
fn a_database_of_usual_size() {
    let prepare = || {
        let with_entries = |seconds: i64| {
            let mut database = with_history(version(1), Vec::new());
            for number in 0..5000 {
                let mut version = version(seconds);
                version.uuid = numbered(1000 + number);
                version.set_field("Title", format!("Example {number}").into(), false);
                database.root.entries.push(Entry {
                    current: version,
                    history: None,
                });
            }
            database
        };
        merging(with_entries(1), with_entries(2))
    };
    assert_says("merging::a_database_of_usual_size", prepare, "done");
}

/// Every object has the same identifier and the same content. Each one needs
/// a new identifier that is not in use yet.
#[test]
fn very_many_equal_objects_to_be_repaired() {
    let prepare = || {
        let mut database = with_history(version(1), Vec::new());
        let group = || Group::with_uuid(numbered(5));
        database.root.groups = (0..50_000).map(|_| group()).collect();
        let icon = || CustomIcon {
            uuid: Some(numbered(5)),
            ..CustomIcon::default()
        };
        database.meta.custom_icons = Some(CustomIcons {
            icons: (0..50_000).map(|_| icon()).collect(),
            ..CustomIcons::default()
        });
        Box::new(move || match repair(&mut database) {
            Ok(repaired) => format!("{} repaired", repaired.len()),
            Err(error) => code::<()>(Err(error)).into(),
        }) as Work
    };
    let test = "merging::very_many_equal_objects_to_be_repaired";
    assert_says(test, prepare, "99999 repaired");
}
