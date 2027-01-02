//! The proof must fail for every result from which something was taken.

mod forms;
mod fuller;
mod icons;
mod objects;
mod references;

use super::*;
use crate::{
    edit::differences,
    kdbx::Attachment,
    merge::{Merged, merge},
    model::{
        AttachedFile, Attribute, Attributes, CustomIcon, CustomIcons, Database, DeletedObject,
        DeletedObjects, Group, History, Unknown,
    },
    secret::SecretBytes,
};

fn uuid(number: u8) -> Uuid {
    Uuid::from_bytes([number; 16])
}

fn at(seconds: i64) -> Time {
    Time::from_seconds(seconds)
}

fn times(changed: i64) -> Option<Times> {
    Some(Times {
        last_modified: at(changed).into(),
        location_changed: at(1).into(),
        ..Times::default()
    })
}

fn version(number: u8, password: &str, changed: i64) -> EntryVersion {
    let mut version = EntryVersion::with_uuid(uuid(number));
    version.set_field("Password", password.into(), true);
    version.set_field("PIN", "0000".into(), true);
    version.attachments.push(AttachedFile {
        name: "note.txt".into(),
        content: Attachment::new(SecretBytes::from(password.as_bytes().to_vec()), false),
        unknown: Unknown::default(),
    });
    version.times = times(changed);
    version
}

fn entry(number: u8, password: &str, changed: i64) -> Entry {
    Entry {
        current: version(number, password, changed),
        history: Some(History::default()),
    }
}

fn group(number: u8, entries: Vec<Entry>, groups: Vec<Group>) -> Group {
    Group {
        times: times(1),
        entries,
        groups,
        ..Group::with_uuid(uuid(number))
    }
}

fn record(number: u8, deleted: i64) -> DeletedObject {
    DeletedObject {
        uuid: uuid(number),
        deleted: at(deleted).into(),
        unknown: Unknown::default(),
    }
}

fn records(database: &mut Database) -> &mut Vec<DeletedObject> {
    &mut database
        .deleted_objects
        .get_or_insert_with(DeletedObjects::default)
        .objects
}

/// Both sides have changed the entry 10. The local one alone has the entry
/// 11 with an icon and the group 3, and it still has the entry 12 and the
/// group 4, which the other one has deleted.
fn sides() -> (Database, Database) {
    let mut with_icon = entry(11, "only here", 5);
    with_icon.current.custom_icon = uuid(90).into();
    let own = vec![entry(10, "older", 5), with_icon, entry(12, "gone", 5)];
    let groups = vec![
        group(3, Vec::new(), Vec::new()),
        group(4, Vec::new(), Vec::new()),
    ];
    let mut local = Database::new(group(1, own, groups));
    local.meta.custom_icons = Some(CustomIcons {
        icons: vec![CustomIcon {
            uuid: Some(uuid(90)),
            last_modified: at(2).into(),
            ..CustomIcon::default()
        }],
        unknown: Unknown::default(),
    });
    let mut remote = Database::new(group(1, vec![entry(10, "newer", 6)], Vec::new()));
    *records(&mut remote) = vec![record(12, 9), record(4, 9)];
    (local, remote)
}

/// What the proof makes of the result of a merge after something was done to
/// it.
fn proven_after(sides: &(Database, Database), falsify: impl FnOnce(&mut Merged)) -> Result<Merged> {
    let mut merged = merge(&sides.0, &sides.1).unwrap();
    falsify(&mut merged);
    let sides = Both {
        local: &sides.0,
        remote: &sides.1,
    };
    let sides = sides.try_map(Index::new).unwrap();
    let digester = &mut Digester::default();
    proven(&sides, merged.database, merged.log, digester)
}

/// Whether a result is proven after something was done to it.
fn is_proven(sides: &(Database, Database), falsify: impl FnOnce(&mut Merged)) -> bool {
    let proven = proven_after(sides, falsify);
    assert!(matches!(
        proven,
        Ok(_) | Err(Error::Merge(MergeProblem::NotProven))
    ));
    proven.is_ok()
}

fn entry_mut(merged: &mut Merged, number: u8) -> &mut Entry {
    merged.database.entry_mut(uuid(number)).unwrap()
}

/// A merge gets its result from [`proven`] alone, so this holds for every merge:
/// if anything is missing, there is no result.
#[test]
fn there_is_no_result_without_a_proof() {
    let sides = sides();
    assert_eq!(proven_after(&sides, |_| {}), merge(&sides.0, &sides.1));
    type Falsify = fn(&mut Merged);
    let cases: [(&str, Falsify); 3] = [
        ("an entry", |merged| {
            let entries = &mut merged.database.root.entries;
            entries.retain(|entry| entry.uuid() != uuid(11));
        }),
        ("a version", |merged| {
            entry_mut(merged, 10).history = None;
        }),
        ("an icon", |merged| {
            merged.database.meta.custom_icons = None;
        }),
    ];
    for (what, falsify) in cases {
        let result = proven_after(&sides, falsify);
        assert_eq!(result, Err(Error::Merge(MergeProblem::NotProven)), "{what}");
    }
}

#[test]
fn a_result_from_which_something_was_taken_is_not_proven() {
    let sides = sides();
    assert!(is_proven(&sides, |_| {}));
    let remove = |merged: &mut Merged, number: u8| {
        let root = &mut merged.database.root;
        root.entries.retain(|entry| entry.uuid() != uuid(number));
        root.groups.retain(|group| group.uuid != uuid(number));
    };
    type Falsify<'f> = &'f dyn Fn(&mut Merged);
    let cases: [(&str, Falsify<'_>); 15] = [
        ("an entry", &|merged| remove(merged, 11)),
        ("a group", &|merged| remove(merged, 3)),
        ("an entry that nobody has deleted", &|merged| {
            remove(merged, 11);
            records(&mut merged.database).push(record(11, 9));
        }),
        ("the record of an entry", &|merged| {
            records(&mut merged.database).retain(|record| record.uuid != uuid(12));
        }),
        ("the record of a group", &|merged| {
            records(&mut merged.database).retain(|record| record.uuid != uuid(4));
        }),
        ("the time of a record", &|merged| {
            records(&mut merged.database)[0].deleted = at(4).into();
            records(&mut merged.database)[1].deleted = at(4).into();
        }),
        ("the losing version", &|merged| {
            entry_mut(merged, 10).history = None;
        }),
        ("the time of the losing version", &|merged| {
            let history = entry_mut(merged, 10).history.as_mut().unwrap();
            history.versions[0].times = times(4);
        }),
        ("the password of the losing version", &|merged| {
            let history = entry_mut(merged, 10).history.as_mut().unwrap();
            history.versions[0].set_field("Password", "newer".into(), true);
        }),
        ("the attachment of the losing version", &|merged| {
            let history = entry_mut(merged, 10).history.as_mut().unwrap();
            history.versions[0].attachments.clear();
        }),
        ("the winning version", &|merged| {
            let entry = entry_mut(merged, 10);
            entry.current = entry.history.as_ref().unwrap().versions[0].clone();
        }),
        ("a field", &|merged| {
            let fields = &mut entry_mut(merged, 11).current.fields;
            fields.retain(|field| field.name.expose() != "PIN");
        }),
        ("the protection of a field", &|merged| {
            entry_mut(merged, 11).current.fields[1].protected = false;
        }),
        ("the reference to an icon", &|merged| {
            entry_mut(merged, 11).current.custom_icon = uuid(91).into();
        }),
        ("an icon that is in use", &|merged| {
            merged.database.meta.custom_icons = None;
            records(&mut merged.database).push(record(90, 9));
        }),
    ];
    for (what, falsify) in cases {
        assert!(!is_proven(&sides, falsify), "{what}");
    }
}

/// The record of the other side must have deleted the object: later than
/// it was changed and moved, and later than it came back.
#[test]
fn a_deletion_that_is_too_old_proves_nothing() {
    let remove = |merged: &mut Merged| {
        merged
            .database
            .root
            .entries
            .retain(|entry| entry.uuid() != uuid(12));
        records(&mut merged.database).retain(|record| record.uuid != uuid(12));
        records(&mut merged.database).push(record(12, 9));
    };
    type Change<'c> = &'c dyn Fn(&mut Database);
    let own = |database: &mut Database, changed: i64, moved: i64| {
        let times = &mut database.entry_mut(uuid(12)).unwrap().current.times;
        let times = times.as_mut().unwrap();
        times.last_modified = at(changed).into();
        times.location_changed = at(moved).into();
    };
    let cases: [(&str, Change<'_>); 4] = [
        ("changed", &|local| own(local, 9, 1)),
        ("moved", &|local| own(local, 5, 9)),
        ("without a time", &|local| {
            local.entry_mut(uuid(12)).unwrap().current.times = None;
        }),
        ("back again", &|local| records(local).push(record(12, 9))),
    ];
    assert!(is_proven(&sides(), remove));
    for (what, change) in cases {
        let mut sides = sides();
        change(&mut sides.0);
        assert!(is_proven(&sides, |_| {}), "{what}");
        assert!(!is_proven(&sides, remove), "{what}");
    }
}

/// The entry 10 of the sides with earlier versions, two of them only on one
/// side.
fn sides_with_histories() -> (Database, Database) {
    let mut sides = sides();
    let versions = |all: [(&str, i64); 2]| {
        let versions = all.map(|(password, changed)| version(10, password, changed));
        Some(History {
            versions: versions.into(),
            ..History::default()
        })
    };
    let entry = sides.0.entry_mut(uuid(10)).unwrap();
    entry.history = versions([("first", 1), ("second", 2)]);
    let entry = sides.1.entry_mut(uuid(10)).unwrap();
    entry.history = versions([("first", 1), ("third", 3)]);
    sides
}

fn versions_mut(merged: &mut Merged) -> &mut Vec<EntryVersion> {
    &mut entry_mut(merged, 10).history.as_mut().unwrap().versions
}

#[test]
fn no_earlier_version_may_be_missing() {
    let sides = sides_with_histories();
    assert!(is_proven(&sides, |merged| {
        assert_eq!(versions_mut(merged).len(), 4);
    }));
    for number in 0..4 {
        assert!(!is_proven(&sides, |merged| {
            versions_mut(merged).remove(number);
        }));
        assert!(!is_proven(&sides, |merged| {
            versions_mut(merged)[number].set_field("Password", "other".into(), true);
        }));
        assert!(!is_proven(&sides, |merged| {
            versions_mut(merged)[number].times = times(4);
        }));
    }
    // The order says nothing.
    assert!(is_proven(&sides, |merged| versions_mut(merged).reverse()));
}

/// The versions behind the limits can be missing, but no other one: the
/// history must be full.
#[test]
fn a_limit_explains_a_missing_version_only_if_the_history_is_full() {
    let size = |versions: [EntryVersion; 3]| {
        let sizes = versions.iter().map(size_with_standard_fields);
        i64::try_from(sizes.sum::<u64>()).unwrap()
    };
    let room_for_three = size([
        version(10, "older", 5),
        version(10, "third", 3),
        version(10, "second", 2),
    ]);
    for (items, size) in [(3, -1), (-1, room_for_three)] {
        let mut sides = sides_with_histories();
        for meta in [&mut sides.0.meta, &mut sides.1.meta] {
            meta.history_max_items = items.into();
            meta.history_max_size = size.into();
        }
        assert!(is_proven(&sides, |merged| {
            assert_eq!(versions_mut(merged).len(), 3);
        }));
        assert!(!is_proven(&sides, |merged| {
            versions_mut(merged).remove(0);
        }));
    }
    // One version stays, however small the limit for the size is.
    let mut one = entry(10, "newer", 6);
    one.history = Some(History {
        versions: vec![version(10, "first", 1)],
        ..History::default()
    });
    let other = entry(10, "newer", 6);
    let sides = [one, other].map(|entry| {
        let mut database = Database::new(group(1, vec![entry], Vec::new()));
        database.meta.history_max_size = 1.into();
        database
    });
    let sides = sides.into();
    assert!(is_proven(&sides, |_| {}));
    assert!(!is_proven(&sides, |merged| versions_mut(merged).clear()));
}

/// The next change of an entry would remove versions if a limit of the local side was
/// smaller now, whatever the other side has.
#[test]
fn no_limit_becomes_smaller() {
    let sides = |own: [i32; 2], others: [i32; 2]| {
        let both = [own, others].map(|[items, size]| {
            let mut database = Database::new(group(1, Vec::new(), Vec::new()));
            database.meta.history_max_items = items.into();
            database.meta.history_max_size = i64::from(size).into();
            database
        });
        both.into()
    };
    let with = |items: i32, size: i64| {
        move |merged: &mut Merged| {
            merged.database.meta.history_max_items = items.into();
            merged.database.meta.history_max_size = size.into();
        }
    };
    for others in [[3, 300], [7, 700], [-1, -1]] {
        let sides = sides([5, 500], others);
        for (items, size, is_enough) in [
            (5, 500, true),
            (6, -1, true),
            (4, 500, false),
            (5, 499, false),
            (-1, 0, false),
        ] {
            assert_eq!(is_proven(&sides, with(items, size)), is_enough);
        }
    }
    let unlimited = sides([-1, -1], [5, 500]);
    assert!(is_proven(&unlimited, |_| {}));
    assert!(!is_proven(&unlimited, with(i32::MAX, -1)));
    assert!(!is_proven(&unlimited, with(-1, i64::MAX)));
}

/// Without a history the losing version is gone, but the log says so.
#[test]
fn a_version_that_the_log_names_may_be_missing() {
    let mut sides = sides();
    sides.0.meta.history_max_items = 0.into();
    sides.1.meta.history_max_items = 0.into();
    assert!(is_proven(&sides, |merged| {
        assert_eq!(merged.log.possibly_changed_on_both_sides.len(), 1);
    }));
    assert!(!is_proven(&sides, |merged| {
        merged.log.possibly_changed_on_both_sides.clear();
    }));
    assert!(!is_proven(&sides, |merged| {
        merged.log.possibly_changed_on_both_sides[0].is_kept = true;
    }));
    // A version that the other side knew and has replaced needs no name.
    let other = &mut sides.1.entry_mut(uuid(10)).unwrap().history;
    other.as_mut().unwrap().versions = vec![version(10, "older", 5)];
    assert!(is_proven(&sides, |merged| {
        assert!(merged.log.possibly_changed_on_both_sides.is_empty());
        assert!(
            merged
                .database
                .entry(uuid(10))
                .unwrap()
                .earlier_versions()
                .is_empty()
        );
    }));
}
