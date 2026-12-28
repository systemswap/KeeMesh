//! A small database for the tests, and what they ask it.

use keemesh_core::{
    Error,
    error::EditProblem,
    kdbx::{self, Attachment, Content, Limits, LockedFile},
    model::{Database, Entry, EntryVersion, Group, History, Time, Times, Uuid, Value},
    secret::SecretBytes,
    xml::{self, can_hold},
};

/// A time near the one at which the tests change something.
pub(crate) fn at(seconds: i64) -> Time {
    Time::from_seconds(63_900_000_000 + seconds)
}

pub(crate) fn uuid(number: u8) -> Uuid {
    Uuid::from_bytes([number; 16])
}

pub(crate) fn problem<T>(problem: EditProblem) -> Result<T, Error> {
    Err(Error::Edit(problem))
}

/// Times that lie before those of the tests and are all different.
pub(crate) fn old_times() -> Times {
    Times {
        created: at(-1000).into(),
        last_modified: at(-900).into(),
        last_accessed: at(-800).into(),
        expiry: at(5000).into(),
        expires: false.into(),
        usage_count: 3.into(),
        location_changed: at(-700).into(),
        ..Times::default()
    }
}

pub(crate) fn attachment(content: &str) -> Attachment {
    Attachment::new(SecretBytes::from(content.as_bytes().to_vec()), false)
}

/// An entry with five fields and an earlier version.
pub(crate) fn entry(number: u8) -> Entry {
    let mut current = EntryVersion::with_uuid(uuid(number));
    current.times = Some(old_times());
    for (name, value) in [
        ("Title", format!("Example {number}")),
        ("UserName", "somebody".into()),
        ("Password", format!("invented {number}")),
        ("URL", "https://example.org".into()),
        ("Notes", String::new()),
    ] {
        current.set_field(name, value.into(), name == "Password");
    }
    let mut earlier = current.clone();
    earlier.set_field("Title", format!("Earlier {number}").into(), false);
    earlier.times = Some(Times {
        last_modified: at(-950).into(),
        ..old_times()
    });
    Entry {
        current,
        history: Some(History {
            versions: vec![earlier],
            ..History::default()
        }),
    }
}

pub(crate) fn group(number: u8, entries: &[u8], groups: Vec<Group>) -> Group {
    Group {
        name: Some(format!("Group {number}").into()),
        times: Some(old_times()),
        entries: entries.iter().map(|number| entry(*number)).collect(),
        groups,
        ..Group::with_uuid(uuid(number))
    }
}

/// The topmost group 1 with the entries 10 to 12. In it the group 2 with 20
/// and 21, in that one the group 3 with 30; beside them the group 4 with 40
/// and the group 5.
pub(crate) fn database() -> Database {
    Database::new(group(
        1,
        &[10, 11, 12],
        vec![
            group(2, &[20, 21], vec![group(3, &[30], Vec::new())]),
            group(4, &[40], Vec::new()),
            group(5, &[], Vec::new()),
        ],
    ))
}

/// The identifiers of the entries in a group.
pub(crate) fn entries_of(database: &Database, group: u8) -> Vec<Uuid> {
    let group = database.group(uuid(group)).unwrap();
    group.entries.iter().map(Entry::uuid).collect()
}

/// The identifiers of the groups in a group.
pub(crate) fn groups_of(database: &Database, group: u8) -> Vec<Uuid> {
    let group = database.group(uuid(group)).unwrap();
    group.groups.iter().map(|group| group.uuid).collect()
}

pub(crate) fn uuids<const N: usize>(numbers: [u8; N]) -> Vec<Uuid> {
    numbers.map(uuid).to_vec()
}

pub(crate) fn current(database: &Database, number: u8) -> &EntryVersion {
    &database.entry(uuid(number)).unwrap().current
}

pub(crate) fn times(database: &Database, number: u8) -> &Times {
    let entry = database.entry(uuid(number));
    let entry = entry.and_then(|entry| entry.current.times.as_ref());
    let group = database.group(uuid(number));
    entry
        .or_else(|| group.and_then(|group| group.times.as_ref()))
        .unwrap()
}

/// The records of deleted objects.
pub(crate) fn records(database: &Database) -> Vec<(Uuid, Option<Time>)> {
    let objects = database.deleted_objects.iter().flat_map(|all| &all.objects);
    objects
        .map(|object| (object.uuid, object.deleted.get()))
        .collect()
}

/// Two objects with the same identifier: the entries 40 and 21 are both 21.
pub(crate) fn with_repeated_identifier() -> Database {
    let mut database = database();
    let entry = database.entry_mut(uuid(40)).unwrap();
    entry.current.uuid = uuid(21);
    database
}

pub(crate) fn known<T>(value: T) -> Value<T> {
    Value::Known(value)
}

/// The database as it is read again: this program has written it, and the
/// marks of the fields are those that follow from the settings and from
/// characters that XML cannot hold.
pub(crate) fn as_saved(database: &Database) -> Database {
    let mut out = database.clone();
    out.meta.generator = Some("KeeMesh".into());
    let mut groups = vec![&mut out.root];
    while let Some(group) = groups.pop() {
        for entry in &mut group.entries {
            let history = entry.history.iter_mut();
            let versions = history.flat_map(|history| &mut history.versions);
            for version in versions.chain([&mut entry.current]) {
                for field in &mut version.fields {
                    field.protected =
                        database.is_protected(field) || !can_hold(field.value.expose());
                }
            }
        }
        groups.extend(&mut group.groups);
    }
    out
}

/// The database after saving and opening.
pub(crate) fn reopened(database: &Database) -> Database {
    let data = file(database);
    let locked = LockedFile::read(&data, &Limits::DESKTOP).unwrap();
    let (_, key) = &*crate::doc::CHEAP;
    let opened = keemesh_core::file::open(&locked, key, &Limits::DESKTOP);
    opened.unwrap().database
}

/// A database as the reader understands what the writer makes of it, without
/// the proof of a save: for one that was put together by hand and that no
/// change would leave behind.
pub(crate) fn as_understood(database: &Database) -> Database {
    let limits = &Limits::DESKTOP;
    let (settings, key) = &*crate::doc::CHEAP;
    let document = xml::write(database, limits).unwrap();
    let content = Content {
        xml: document.xml.expose(),
        attachments: &document.attachments,
        inner_key: document.inner_key,
    };
    let data = kdbx::save(content, settings, key, limits).unwrap();
    let locked = LockedFile::read(&data, limits).unwrap();
    let opened = keemesh_core::file::open(&locked, key, limits);
    opened.unwrap().database
}

/// A file with the database and the key of the tests.
pub(crate) fn file(database: &Database) -> Vec<u8> {
    let (settings, key) = &*crate::doc::CHEAP;
    keemesh_core::file::save(database, settings, key, &Limits::DESKTOP).unwrap()
}
