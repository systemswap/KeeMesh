//! Databases with random content. Whatever can be in the model is still there
//! after it was written and read, and the document is what the schema asks
//! for. The numbers are the same in every run.

use keemesh_core::{
    file,
    kdbx::{Limits, LockedFile},
    merge::{merge, repair},
    model::Database,
    xml::{self, Remarks},
};

use crate::{
    cli::Cli,
    doc::{CHEAP, content, read_with, unlocked_bytes, with_group, write_with},
    models::Maker,
    others::entries_of_the_crate,
    roundtrip::as_saved,
    schema::assert_valid,
    support::default_key,
};

/// As [`as_saved`]. A value that XML cannot hold comes back as a protected
/// one, and a part that an association lacks as an empty one.
pub(crate) fn expected(database: &Database) -> Database {
    let mut database = database.clone();
    let mut groups = vec![&mut database.root];
    while let Some(group) = groups.pop() {
        groups.extend(&mut group.groups);
        for entry in &mut group.entries {
            let history = entry.history.iter_mut();
            let versions = history.flat_map(|history| &mut history.versions);
            for version in versions.chain([&mut entry.current]) {
                for field in &mut version.fields {
                    field.protected |= !xml::can_hold(field.value.expose());
                }
                let auto_type = version.auto_type.iter_mut();
                for association in auto_type.flat_map(|all| &mut all.associations) {
                    association.window.get_or_insert_default();
                    association.sequence.get_or_insert_default();
                }
            }
        }
    }
    as_saved(&database)
}

#[test]
fn random_databases_come_back_as_they_were() {
    let mut documents = Vec::new();
    for seed in 0..300 {
        let database = Maker::new(seed, true).database();
        let document = xml::write(&database, &Limits::DESKTOP).unwrap();
        documents.push((seed.to_string(), document.xml.expose().to_vec()));
        let file = unlocked_bytes(
            document.xml.expose(),
            &document.attachments,
            document.inner_key,
        );
        let (again, remarks) = xml::read(&file.payload, &Limits::DESKTOP).unwrap();
        assert_eq!(remarks, Remarks::default(), "{seed}");
        assert!(again == expected(&database), "{seed}");
        assert!(write_with(&again) == write_with(&database), "{seed}");
    }
    assert_valid(&documents);
}

/// Every place that can hold something unknown has some of it here.
fn with_unknown(database: &Database) -> Database {
    let document = xml::write(database, &Limits::DESKTOP).unwrap();
    let mut text = String::from_utf8(document.xml.expose().to_vec()).unwrap();
    for (number, place) in [
        "KeePassFile",
        "Meta",
        "MemoryProtection",
        "CustomIcons",
        "Icon",
        "CustomData",
        "Item",
        "Root",
        "Group",
        "Times",
        "Entry",
        "String",
        "Binary",
        "AutoType",
        "Association",
        "History",
        "DeletedObjects",
        "DeletedObject",
    ]
    .into_iter()
    .enumerate()
    {
        let start = format!("<{place}>");
        text = text.replace(&start, &format!("{start}<Other a=\"{number}\">x</Other>"));
    }
    let file = unlocked_bytes(text.as_bytes(), &document.attachments, document.inner_key);
    xml::read(&file.payload, &Limits::DESKTOP).unwrap().0
}

#[test]
fn a_copy_has_everything() {
    for seed in 0..200 {
        let database = Maker::new(seed, true).database();
        assert!(database.copy().unwrap() == database, "{seed}");
        let unusual = with_unknown(&database);
        assert!(unusual != expected(&database), "{seed}");
        assert!(unusual.copy().unwrap() == unusual, "{seed}");
    }
}

/// A merge puts a new database together. What nobody takes over there would be
/// gone, although both sides have it (SYNC-20, SYNC-23).
#[test]
fn a_merge_with_itself_has_everything() {
    for seed in 0..200 {
        let database = Maker::new(seed, true).database();
        let usual = expected(&database);
        for mut database in [usual, with_unknown(&database)] {
            repair(&mut database).unwrap();
            let merged = merge(&database, &database).unwrap();
            assert!(merged.database == database, "{seed}");
        }
    }
}

/// The smallest limit for the content with which something succeeds.
fn smallest_limit(succeeds: impl Fn(&Limits) -> bool) -> u64 {
    let with = |content| Limits {
        content,
        ..Limits::DESKTOP
    };
    let (mut fails, mut works) = (0, Limits::DESKTOP.content);
    assert!(succeeds(&with(works)) && !succeeds(&with(fails)));
    while works - fails > 1 {
        let middle = fails.midpoint(works);
        if succeeds(&with(middle)) {
            works = middle;
        } else {
            fails = middle;
        }
    }
    works
}

/// The writer counts the memory exactly like the reader. Otherwise somebody
/// could save a database and never open it again.
#[test]
fn what_can_be_written_can_be_read() {
    let unusual = "<Name a=\"1\" b=\"&#xA;\">n</Name>stray<New c=\"2\">x<Deep Protected=\"True\">\
                   [[secret]]</Deep></New><IconID>red</IconID><Times f=\"4\" e=\"5\"></Times>\
                   <Times e=\"6\"></Times>more<Notes></Notes>\
                   <New><Value Ref=\"0\" g=\"7\">text</Value><Value Ref=\"1\"/>\
                   <Value Ref=\"0\" Protected=\"True\">[[]]</Value></New>\
                   <CustomIconUUID d=\"3\">AAAAAAAAAAAAAAAAAAAAAA==</CustomIconUUID>";
    let contents = [content("content", false)];
    let (unusual, _) = read_with(&with_group(unusual), &contents).unwrap();
    let random = (0..60).map(|seed| Maker::new(seed, true).database());
    for database in random.chain([unusual]) {
        let document = xml::write(&database, &Limits::DESKTOP).unwrap();
        let file = unlocked_bytes(
            document.xml.expose(),
            &document.attachments,
            document.inner_key,
        );
        let writes = smallest_limit(|limits| xml::write(&database, limits).is_ok());
        let reads = smallest_limit(|limits| xml::read(&file.payload, limits).is_ok());
        assert_eq!(reads, writes);
    }
}

/// Other programs open what this one writes, also if the content is unusual.
#[test]
fn others_open_random_databases() {
    let (settings, key) = &*CHEAP;
    let cli = Cli::find();
    for seed in 0..40 {
        let database = Maker::new(seed, false).database();
        let data = file::save(&database, settings, key, &Limits::DESKTOP).unwrap();
        let locked = LockedFile::read(&data, &Limits::DESKTOP).unwrap();
        let opened = file::open(&locked, key, &Limits::DESKTOP).unwrap();
        assert!(opened.database == as_saved(&database), "{seed}");

        let found = entries_of_the_crate(&data, &default_key());
        assert_eq!(found.len(), database.entries().count(), "{seed}");
        for entry in database.entries() {
            let (fields, attachments) = &found[&entry.uuid().as_bytes()[..]];
            for field in &entry.current.fields {
                let value = field.value.expose();
                // The crate drops a readable value of nothing but white space.
                if !value.trim().is_empty() {
                    assert_eq!(fields[field.name.expose()], value, "{seed}");
                }
            }
            for file in &entry.current.attachments {
                assert_eq!(
                    &attachments[file.name.expose()],
                    file.content.data().expose()
                );
            }
        }
        if let Some(cli) = &cli {
            let export = cli.export_data(&data, &default_key());
            assert!(export.is_ok(), "{seed}: {export:?}");
        }
    }
}
