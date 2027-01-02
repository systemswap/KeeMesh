//! How long a merge takes. With four times as many objects it takes about four
//! times as long, and never sixteen times.

use keemesh_core::{
    edit::{add_icon, change_entry},
    kdbx::Attachment,
    merge::merge,
    model::{
        AttachedFile, Database, DeletedObject, DeletedObjects, Entry, EntryVersion, Group, History,
        Time, Times, Unknown, Uuid,
    },
    secret::SecretBytes,
};

use crate::example::{at, attachment, old_times};

/// Seconds that this thread has computed. The time on the clock would depend on
/// what else the computer does.
fn computed() -> f64 {
    let times = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap();
    let nanoseconds: f64 = times.split_whitespace().next().unwrap().parse().unwrap();
    nanoseconds / 1e9
}

fn numbered(kind: u8, number: usize) -> Uuid {
    let mut bytes = [kind; 16];
    bytes[..8].copy_from_slice(&number.to_le_bytes());
    Uuid::from_bytes(bytes)
}

fn changed_at(time: Time) -> Option<Times> {
    Some(Times {
        last_modified: time.into(),
        ..old_times()
    })
}

/// An entry of a usual size with this many earlier versions.
fn entry(number: usize, icon: Uuid, versions: usize) -> Entry {
    let version = |age: usize| {
        let mut version = EntryVersion::with_uuid(numbered(2, number));
        for (name, value) in [
            ("Title", format!("Example {number}")),
            ("UserName", "somebody@example.org".into()),
            ("Password", format!("invented {number} {age}")),
            ("URL", "https://example.org/login".into()),
            ("Notes", "Some words about the entry.\n".repeat(4)),
        ] {
            version.set_field(name, value.into(), name == "Password");
        }
        version.attachments = vec![AttachedFile {
            name: "file".into(),
            content: attachment("content"),
            unknown: Unknown::default(),
        }];
        version.custom_icon = icon.into();
        version.times = changed_at(at(-10 - i64::try_from(age).unwrap()));
        version
    };
    Entry {
        current: version(0),
        history: Some(History {
            versions: (1..=versions).rev().map(version).collect(),
            ..History::default()
        }),
    }
}

/// Groups with 100 entries each.
fn database(entries: usize, versions: usize) -> Database {
    let mut database = Database::new(Group::with_uuid(numbered(0, 1)));
    let icon = SecretBytes::from(vec![1; 1000]);
    let icon = add_icon(&mut database, icon, "icon", at(-9000)).unwrap();
    for number in 0..entries {
        if number % 100 == 0 {
            let mut group = Group::with_uuid(numbered(1, number / 100));
            group.times = Some(old_times());
            database.root.groups.push(group);
        }
        let group = database.root.groups.last_mut().unwrap();
        group.entries.push(entry(number, icon, versions));
    }
    database
}

/// The same database on two devices. Each of them has changed some of the
/// entries, a few of them are the same ones.
fn two_devices(entries: usize) -> (Database, Database) {
    let database = database(entries, 10);
    let change = |every: usize, time: i64| {
        let mut database = database.clone();
        for number in (0..entries).step_by(every).take(100) {
            let uuid = numbered(2, number);
            let mut version = database.entry(uuid).unwrap().current.clone();
            version.set_field("Password", format!("new {time}").into(), true);
            change_entry(&mut database, uuid, version, at(time)).unwrap();
        }
        database
    };
    (change(7, 10), change(11, 20))
}

/// Everything is different: no entry has the same version on both sides.
fn all_changed(entries: usize) -> (Database, Database) {
    let one = database(entries, 10);
    let mut other = one.clone();
    let groups = other.root.groups.iter_mut();
    for entry in groups.flat_map(|group| &mut group.entries) {
        entry.current.set_field("Title", "Other".into(), false);
        entry.current.times = changed_at(at(5));
    }
    (one, other)
}

/// Groups that lie in each other in long chains, on the other side in the
/// opposite order, so that nearly every move excludes others.
fn turned_chains(groups: usize) -> (Database, Database) {
    const LENGTH: usize = 500;
    let chain = |numbers: &mut dyn Iterator<Item = usize>| {
        let mut inner = Vec::new();
        for number in numbers {
            let mut group = Group::with_uuid(numbered(1, number));
            group.times = Some(Times {
                location_changed: at(i64::try_from(number * 7919 % groups).unwrap()).into(),
                ..old_times()
            });
            group.groups = inner;
            inner = vec![group];
        }
        inner
    };
    let (mut one, mut other) = (Vec::new(), Vec::new());
    for first in (0..groups).step_by(LENGTH) {
        one.extend(chain(&mut (first..first + LENGTH)));
        other.extend(chain(&mut (first..first + LENGTH).rev()));
    }
    let database = |groups: Vec<Group>| {
        let mut root = Group::with_uuid(numbered(0, 1));
        root.groups = groups;
        Database::new(root)
    };
    (database(one), database(other))
}

/// One entry with a long history on both sides, all of it from one second.
fn long_histories(versions: usize) -> (Database, Database) {
    let make = |first: usize| {
        let mut database = database(1, 0);
        database.meta.history_max_items = (-1).into();
        database.meta.history_max_size = (-1).into();
        let entry = &mut database.root.groups[0].entries[0];
        let history = &mut entry.history.as_mut().unwrap().versions;
        for number in first..first + versions {
            let mut version = EntryVersion::with_uuid(numbered(2, 0));
            version.set_field("Title", format!("Example {number}").into(), false);
            version.times = changed_at(at(-10));
            history.push(version);
        }
        database
    };
    (make(0), make(versions / 2))
}

/// One entry whose history has the same version again and again. Each of them
/// was moved at another time, which makes no other version of it. Both sides
/// have them, and one has used the entry since.
fn one_version_again_and_again(versions: usize) -> (Database, Database) {
    let mut one = database(1, 0);
    let entry = &mut one.root.groups[0].entries[0];
    let history = &mut entry.history.as_mut().unwrap().versions;
    for number in 0..versions {
        let mut version = entry.current.clone();
        version.times = Some(Times {
            last_modified: at(-20).into(),
            location_changed: at(i64::try_from(number).unwrap()).into(),
            ..old_times()
        });
        history.push(version);
    }
    let mut other = one.clone();
    let entry = &mut other.root.groups[0].entries[0];
    entry.current.times.as_mut().unwrap().usage_count = 77.into();
    (one, other)
}

/// One entry whose versions all have the same large attachment. The files of
/// both sides were read one after the other and share nothing.
fn one_attachment(versions: usize) -> (Database, Database) {
    let make = |changed: i64| {
        let mut database = database(1, 0);
        database.meta.history_max_items = (-1).into();
        database.meta.history_max_size = (-1).into();
        let content = Attachment::new(SecretBytes::from(vec![7; 10_000_000]), false);
        let entry = &mut database.root.groups[0].entries[0];
        entry.current.times = changed_at(at(changed));
        let history = &mut entry.history.as_mut().unwrap().versions;
        for number in 0..versions {
            let mut version = EntryVersion::with_uuid(numbered(2, 0));
            version.attachments = vec![AttachedFile {
                name: "file".into(),
                content: content.clone(),
                unknown: Unknown::default(),
            }];
            let age = i64::try_from(versions - number).unwrap();
            version.times = changed_at(at(-100 - age));
            history.push(version);
        }
        database
    };
    (make(1), make(2))
}

/// One side has deleted everything, and both have old records.
fn deleted(entries: usize) -> (Database, Database) {
    let mut one = database(entries, 0);
    let mut other = Database::new(Group::with_uuid(one.root.uuid));
    let records = |kind: u8, count: usize| {
        (0..count).map(move |number| DeletedObject {
            uuid: numbered(kind, number),
            deleted: at(100).into(),
            unknown: Unknown::default(),
        })
    };
    let list = |objects: Vec<_>| {
        Some(DeletedObjects {
            objects,
            ..DeletedObjects::default()
        })
    };
    one.deleted_objects = list(records(9, entries).collect());
    let objects = records(1, entries.div_ceil(100)).chain(records(2, entries));
    other.deleted_objects = list(objects.collect());
    (one, other)
}

#[test]
#[ignore = "measures time; needs an optimised build"]
fn performance() {
    type Make = fn(usize) -> (Database, Database);
    let cases: [(&str, Make, usize, f64); 7] = [
        ("two devices", two_devices, 10_000, 0.7),
        ("all entries changed", all_changed, 10_000, 1.5),
        ("turned chains of groups", turned_chains, 40_000, 1.2),
        ("histories of one second", long_histories, 20_000, 1.0),
        (
            "one version again and again",
            one_version_again_and_again,
            8_000,
            0.3,
        ),
        ("one large attachment", one_attachment, 8_000, 0.2),
        ("everything deleted", deleted, 10_000, 0.2),
    ];
    for (name, make, count, limit) in cases {
        let measure = |count: usize| {
            let (local, remote) = make(count);
            let run = |_| {
                let start = computed();
                let merged = merge(&local, &remote).unwrap();
                let time = computed() - start;
                drop(merged);
                time
            };
            (0..3).map(run).fold(f64::MAX, f64::min)
        };
        let (small, large) = (measure(count / 4), measure(count));
        println!(
            "{name}: {:.0} ms, four times as many {:.0} ms",
            small * 1e3,
            large * 1e3
        );
        assert!(large < limit, "{name} takes {large} s");
        // Half as much again for lists that do not fit into the caches any more.
        // The system counts in steps of up to ten milliseconds.
        let is_proportional = large < 6.5 * small.max(0.01);
        assert!(is_proportional, "{name}: {small} s, then {large} s");
    }
}
