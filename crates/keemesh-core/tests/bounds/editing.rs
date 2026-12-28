//! Changes to entries and groups with long lists, when there is no memory for
//! a copy of the list. A change reports it and does nothing by halves.

use keemesh_core::{
    edit::{
        EntryPart, GroupProperties, add_group, change_entry, change_group, delete_icons,
        differences, icon_uses, is_same_content, remove_unused_icons, restore_part,
        restore_version, set_history_limits,
    },
    model::{Database, Time, Uuid},
};

use crate::{
    Work, assert_says, code,
    doc::{read, with_top},
    leave_only,
};

/// The length of each list.
const LENGTH: usize = 40_000;

/// Memory for a change. A list of this length needs more.
const LEFT: usize = 128 << 10;

const ENTRY: &str = "AAAAAAAAAAAAAAAAAAAAAQ==";
const GROUP: &str = "AAAAAAAAAAAAAAAAAAAAAg==";
const VERSIONED: &str = "AAAAAAAAAAAAAAAAAAAAAw==";

fn uuid(last: u8) -> Uuid {
    let mut bytes = [0; 16];
    bytes[15] = last;
    Uuid::from_bytes(bytes)
}

fn now() -> Time {
    Time::from_seconds(63_950_000_000)
}

fn many(item: impl Fn(usize) -> String) -> String {
    (0..LENGTH).map(item).collect()
}

/// An entry with an earlier version, both with long lists; a group with many
/// tags; an entry with many versions; and many pictures.
fn database() -> Database {
    let version = |value: &str| {
        let field = |n| format!("<String><Key>{n}</Key><Value>{value}</Value></String>");
        let unknown = many(|_| format!("<other>{value}</other>"));
        format!("<UUID>{ENTRY}</UUID>{unknown}{}", many(field))
    };
    let history = format!("<History><Entry>{}</Entry></History>", version("before"));
    let versions = many(|_| format!("<Entry><UUID>{VERSIONED}</UUID></Entry>"));
    let tags = many(|n| format!("{n};"));
    let icons = many(|n| format!("<Icon><UUID>{n:021}A==</UUID><Data>AAAA</Data></Icon>"));
    let document = with_top(&format!(
        "<Entry>{}{history}</Entry>\
         <Entry><UUID>{VERSIONED}</UUID><History>{versions}</History></Entry>\
         <Group><UUID>{GROUP}</UUID><Tags>{tags}</Tags></Group>",
        version("now")
    ));
    let meta = format!("<CustomIcons>{icons}</CustomIcons></Meta>");
    read(&document.replacen("</Meta>", &meta, 1)).unwrap().0
}

/// Does something with the database when there is hardly any memory left.
fn with_little_memory(work: impl FnOnce(&mut Database) -> String + 'static) -> Work {
    let mut database = database();
    Box::new(move || {
        let _taken = leave_only(LEFT);
        work(&mut database)
    })
}

#[test]
fn an_earlier_version_is_restored() {
    let prepare = || with_little_memory(|d| code(restore_version(d, uuid(1), 0, now())).into());
    let test = "editing::an_earlier_version_is_restored";
    assert_says(test, prepare, "out-of-memory");
}

#[test]
fn a_part_of_an_earlier_version_is_restored() {
    let prepare = || {
        let part = EntryPart::Unknown;
        with_little_memory(move |d| code(restore_part(d, uuid(1), 0, &part, now())).into())
    };
    let test = "editing::a_part_of_an_earlier_version_is_restored";
    assert_says(test, prepare, "out-of-memory");
}

#[test]
fn an_entry_is_changed() {
    let prepare = || {
        let version = database().root.entries[0].current.copy().unwrap();
        with_little_memory(|d| code(change_entry(d, uuid(1), version, now())).into())
    };
    let test = "editing::an_entry_is_changed";
    assert_says(test, prepare, "out-of-memory");
}

#[test]
fn versions_are_compared() {
    let prepare = || {
        with_little_memory(|d| {
            let entry = &d.root.entries[0];
            let (left, right) = (&entry.current, &entry.earlier_versions()[0]);
            let is_same = code(is_same_content(left, right));
            format!("{is_same} {}", code(differences(left, right)))
        })
    };
    let test = "editing::versions_are_compared";
    assert_says(test, prepare, "out-of-memory out-of-memory");
}

#[test]
fn a_version_is_copied() {
    let prepare = || with_little_memory(|d| code(d.root.entries[0].current.copy()).into());
    let test = "editing::a_version_is_copied";
    assert_says(test, prepare, "out-of-memory");
}

#[test]
fn a_group_is_changed() {
    let prepare = || {
        let mut properties = GroupProperties::of(&database().root.groups[0]).unwrap();
        properties.name = "new".into();
        with_little_memory(move |d| {
            let changed = code(change_group(d, uuid(2), &properties, now()));
            format!(
                "{changed} {}",
                code(add_group(d, uuid(2), &properties, now()))
            )
        })
    };
    let test = "editing::a_group_is_changed";
    assert_says(test, prepare, "out-of-memory out-of-memory");
}

#[test]
fn pictures_are_counted_and_deleted() {
    let prepare = || {
        with_little_memory(|d| {
            let uses = code(icon_uses(d));
            let unused = code(remove_unused_icons(d, now()));
            format!(
                "{uses} {unused} {}",
                code(delete_icons(d, &[uuid(9)], None, now()))
            )
        })
    };
    let test = "editing::pictures_are_counted_and_deleted";
    assert_says(test, prepare, "out-of-memory out-of-memory out-of-memory");
}

/// Which versions are too many cannot be found out. None is lost then.
#[test]
fn a_history_is_shortened() {
    let prepare = || {
        with_little_memory(|d| {
            let removed = set_history_limits(d, Some(5), None, now());
            let kept = d.root.entries[1].earlier_versions().len();
            format!("{removed} {}", kept == LENGTH)
        })
    };
    let test = "editing::a_history_is_shortened";
    assert_says(test, prepare, "0 true");
}
