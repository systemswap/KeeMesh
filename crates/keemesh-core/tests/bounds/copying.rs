//! A copy of a whole database when there is not enough memory for it.

use keemesh_core::{
    Error,
    model::{
        CustomIcon, CustomIcons, Database, DeletedObject, DeletedObjects, Entry, EntryVersion,
        Group, History, Unknown, Uuid, Value,
    },
};

use crate::{Work, assert_says, leave_only};

/// How much more memory each attempt gets.
const STEP: usize = 256 << 10;

fn numbered(number: u32) -> Uuid {
    let mut bytes = [0; 16];
    bytes[..4].copy_from_slice(&number.to_le_bytes());
    Uuid::from_bytes(bytes)
}

fn entry(number: u32) -> Entry {
    let version = |password: &str| {
        let mut version = EntryVersion::with_uuid(numbered(number));
        version.set_field("Title", "Example".into(), false);
        version.set_field("Password", password.into(), true);
        version
    };
    Entry {
        current: version("new"),
        history: Some(History {
            versions: vec![version("old")],
            ..History::default()
        }),
    }
}

/// Icons, groups in each other and beside each other with entries, and records
/// of deletions.
fn database() -> Database {
    let mut inner = Group::with_uuid(numbered(1));
    for number in 0..60 {
        let mut group = Group::with_uuid(numbered(100 + number));
        group.entries = (0..20).map(entry).collect();
        group.groups = vec![inner, Group::with_uuid(numbered(number))];
        inner = group;
    }
    let mut database = Database::new(inner);
    let icon = |number| CustomIcon {
        uuid: Some(numbered(number)),
        ..CustomIcon::default()
    };
    database.meta.custom_icons = Some(CustomIcons {
        icons: (0..10_000).map(icon).collect(),
        ..CustomIcons::default()
    });
    let record = |number| DeletedObject {
        uuid: numbered(number),
        deleted: Value::Absent,
        unknown: Unknown::default(),
    };
    database.deleted_objects = Some(DeletedObjects {
        objects: (0..20_000).map(record).collect(),
        ..DeletedObjects::default()
    });
    database
}

/// The memory ends at another place each time. The copy always reports it, and
/// the program goes on.
#[test]
fn a_database_is_copied() {
    let prepare = || {
        let database = database();
        let work = move || {
            let mut failures = 0;
            loop {
                let taken = leave_only(failures * STEP);
                let copy = database.copy();
                drop(taken);
                match copy {
                    Ok(copy) if copy == database && failures > 10 => return "done".to_owned(),
                    Ok(_) => return format!("a copy after {failures} failures"),
                    Err(Error::OutOfMemory) => failures += 1,
                    Err(error) => return error.code().to_owned(),
                }
            }
        };
        Box::new(work) as Work
    };
    assert_says("copying::a_database_is_copied", prepare, "done");
}
