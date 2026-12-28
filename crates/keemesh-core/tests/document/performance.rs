//! Measures a large database. Only an optimised build says anything:
//!
//! ```text
//! cargo test --release -p keemesh-core --test document -- --ignored --nocapture performance
//! ```

use std::time::Instant;

use keemesh_core::{
    file,
    kdbx::{Attachment, Compression, Limits, LockedFile},
    model::{Database, Entry, EntryVersion, Field, Group, History, Time, Times, Uuid},
    secret::SecretBytes,
    xml,
};

use crate::{
    doc::{CHEAP, unlocked_bytes},
    guard::peak_memory,
    models::Maker,
};

fn times(number: i64) -> Times {
    let time = Time::from_seconds(63_800_000_000 + number);
    Times {
        created: time.into(),
        last_modified: time.into(),
        last_accessed: time.into(),
        expiry: time.into(),
        expires: false.into(),
        usage_count: 3.into(),
        location_changed: time.into(),
        ..Times::default()
    }
}

fn version(uuid: Uuid, number: usize, age: usize, file: &Attachment) -> EntryVersion {
    let mut version = EntryVersion::with_uuid(uuid);
    version.icon = 0.into();
    version.times = Some(times(i64::try_from(number * 10 + age).unwrap()));
    version.tags = Some("example;invented".into());
    for (name, value, protected) in [
        ("Title", format!("Example entry number {number}"), false),
        ("UserName", format!("user{number}@example.org"), false),
        ("Password", format!("invented-{number}-{age}-Xy7&<q"), true),
        (
            "URL",
            format!("https://www{number}.example.org/login"),
            false,
        ),
        (
            "Notes",
            "Some lines\nof notes, not too long.\n".repeat(3),
            false,
        ),
        ("Customer number", format!("{number:08}"), false),
        ("PIN", format!("{:04}", number % 10_000), true),
    ] {
        version.fields.push(Field {
            name: name.into(),
            value: value.into(),
            protected,
            unknown: Default::default(),
        });
    }
    if number % 20 == 0 {
        version.set_attachment("file.pdf", file.clone());
    }
    version
}

/// A database with this many entries, fifty in each group, and three earlier
/// versions of each entry.
fn database(count: usize) -> Database {
    let mut root = Group::new("Example").unwrap();
    for number in 0..count {
        if number % 50 == 0 {
            root.groups
                .push(Group::new(&format!("Group {number}")).unwrap());
        }
        let group = root.groups.last_mut().unwrap();
        let mut entry = Entry::new().unwrap();
        let uuid = entry.uuid();
        let content = number.to_le_bytes().repeat(2500);
        let file = Attachment::new(SecretBytes::from(content), true);
        entry.current = version(uuid, number, 9, &file);
        entry.history = Some(History {
            versions: (0..3)
                .map(|age| version(uuid, number, age, &file))
                .collect(),
            ..History::default()
        });
        group.entries.push(entry);
    }
    Database::new(root)
}

/// Milliseconds for one of the fastest of three runs, and the result.
fn measured<T>(mut run: impl FnMut() -> T) -> (f64, T) {
    let mut one = || {
        let start = Instant::now();
        let result = run();
        (start.elapsed().as_secs_f64() * 1000.0, result)
    };
    let mut best = one();
    for _ in 0..2 {
        let next = one();
        if next.0 < best.0 {
            best = next;
        }
    }
    best
}

#[test]
#[ignore = "measures time; needs an optimised build"]
fn performance() {
    const MIB: f64 = 1024.0 * 1024.0;
    println!("\nentries: document MiB; write, read, clone and compare in ms; peak MiB so far");
    let mut per_entry = Vec::new();
    for count in [2_500, 5_000, 10_000, 20_000, 40_000] {
        let database = database(count);
        let limits = &Limits::DESKTOP;
        let (writing, document) = measured(|| xml::write(&database, limits).unwrap());
        let size = document.xml.len() as f64 / MIB;
        let file = unlocked_bytes(
            document.xml.expose(),
            &document.attachments,
            document.inner_key,
        );
        let (reading, (again, remarks)) = measured(|| xml::read(&file.payload, limits).unwrap());
        assert_eq!(remarks, xml::Remarks::default());
        let (copying, copy) = measured(|| again.clone());
        assert!(copy == again);
        assert_eq!(again.entries().count(), count);
        println!(
            "{count}: {size:.1}; {writing:.0}, {reading:.0}, {copying:.0}; {}",
            peak_memory()
        );
        per_entry.push((writing + reading) / count as f64);
    }
    // Something quadratic would need sixteen times as long for each entry.
    assert!(per_entry[4] < 3.0 * per_entry[0], "{per_entry:?}");
}

/// The whole way from a database to a file and back. In a process of its own
/// the peaks are those of this database.
fn measure_whole_file(database: Database) {
    let (settings, key) = &*CHEAP;
    let mut settings = settings.clone();
    settings.compression = Compression::GZip;
    let limits = &Limits::DESKTOP;
    let count = database.entries().count();
    let save = || file::save(&database, &settings, key, limits).unwrap();
    let before = peak_memory();
    drop(save());
    let after_saving = peak_memory();
    let (saving, data) = measured(save);
    drop(database);
    let (opening, opened) = measured(|| {
        let locked = LockedFile::read(&data, limits).unwrap();
        file::open(&locked, key, limits).unwrap()
    });
    assert_eq!(opened.database.entries().count(), count);
    println!(
        "\n{count} entries with 3 earlier versions each, {} KiB: save {saving:.0} ms, open \
         {opening:.0} ms; peak {before} MiB with the database alone, {after_saving} MiB after \
         saving",
        data.len() / 1024,
    );
}

/// The size that the requirements name.
#[test]
#[ignore = "measures time; needs an optimised build"]
fn performance_of_a_whole_file() {
    measure_whole_file(database(10_000));
}

#[test]
#[ignore = "measures time; needs an optimised build"]
fn performance_of_a_usual_file() {
    measure_whole_file(database(500));
}

/// The same number of entries and 50 MiB that cannot be compressed.
#[test]
#[ignore = "measures time; needs an optimised build"]
fn performance_with_large_attachments() {
    let mut database = database(10_000);
    let mut maker = Maker::new(1, false);
    for entry in &mut database.root.groups[0].entries {
        let content = SecretBytes::from(maker.bytes(1 << 20));
        let content = Attachment::new(content, false);
        entry.current.set_attachment("large", content);
    }
    measure_whole_file(database);
}
