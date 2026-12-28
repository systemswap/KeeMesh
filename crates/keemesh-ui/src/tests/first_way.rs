//! From the first start to a database that is locked, unlocked and changed,
//! with a look at the file on the disk after each step.

use std::sync::Arc;

use keemesh_core::{
    model::{Database, Entry, field_name},
    totp,
};
use keemesh_platform::testing::TestFolder;

use super::{
    bench::{Bench, LIST, Setup, start_again},
    sample,
};
use crate::generated::{Command, NewDatabase, Page, Question};
use slint::{ComponentHandle, platform::Key};

#[test]
fn a_new_database_is_in_the_list_at_the_next_start() {
    let bench = Bench::new();
    bench.create_database("Example");
    // The first program still runs: it can end in any way after this.
    start_again(&bench.folder, |bench| {
        bench.press("Example");
        bench.unlock();
    });
}

/// The caret is where it is needed next, also for somebody without a mouse.
#[test]
fn a_database_is_created_locked_and_unlocked_with_the_keyboard() {
    let bench = Bench::new();
    bench.key(Key::Return);
    assert_eq!(bench.page(), Page::NewDatabase);
    bench.type_text("Example");
    let page = bench.window.global::<NewDatabase>();
    assert_eq!(page.get_name(), "Example");
    for _ in 0..3 {
        bench.key(Key::Tab);
    }
    bench.type_text(sample::PASSWORD);
    for _ in 0..2 {
        bench.key(Key::Tab);
    }
    bench.type_text(sample::PASSWORD);
    bench.key(Key::Return);
    // Enter is "Later".
    assert_eq!(bench.question(), Question::SetUpCentral);
    bench.key(Key::Return);
    assert_eq!(bench.question(), Question::None);
    assert_eq!(bench.page(), Page::Main);
    bench.control_key('i');
    bench.type_text("Mail");
    bench.control_key('s');
    assert_eq!(bench.page(), Page::Main);
    assert_eq!(bench.rows(LIST), ["Mail"]);
    // The list has the keyboard, and the editor takes it.
    bench.key(Key::Return);
    assert_eq!(bench.page(), Page::EntryEditor);
    bench.key(Key::Escape);
    bench.control_key('l');
    assert_eq!(bench.page(), Page::Unlock);
    bench.type_text(sample::PASSWORD);
    bench.key(Key::Return);
    assert_eq!(bench.page(), Page::Main);
}

#[test]
fn the_password_can_be_typed_after_a_change_to_another_locked_database() {
    let bench = Bench::new();
    for name in ["First", "Second"] {
        bench.create_database(name);
        bench.run(Command::Lock);
        bench.run(Command::StartPage);
    }
    bench.run(Command::NextTab);
    bench.run(Command::NextTab);
    assert_eq!(bench.page(), Page::Unlock);
    bench.type_text(sample::PASSWORD);
    bench.key(Key::Return);
    assert_eq!(bench.page(), Page::Main);
}

#[test]
fn a_new_database_is_suggested_among_the_documents() {
    let folder = Arc::new(TestFolder::new());
    let documents = folder.path().join("documents");
    std::fs::create_dir(&documents).unwrap();
    let bench = Bench::with(Arc::clone(&folder), Setup::default());
    let file = bench.create_database("Example");
    assert_eq!(file.parent(), Some(documents.as_path()));
    sample::read(&file, |database| {
        assert_eq!(database.root.name(), "Example")
    });
    assert!(!folder.path().join("data/Example.kdbx").exists());
}

/// The only entry in the group "Shopping".
fn shop(database: &Database) -> &Entry {
    let group = &database.root.groups[0];
    assert_eq!(group.name(), "Shopping");
    assert_eq!(group.entries.len(), 1);
    &group.entries[0]
}

#[test]
fn a_database_is_created_filled_changed_locked_and_unlocked() {
    let folder = Arc::new(TestFolder::new());
    let note = folder.path().join("note.txt");
    std::fs::write(&note, b"an invented note").unwrap();
    let saved_note = folder.path().join("saved.txt");
    let bench = Bench::with(
        folder,
        Setup {
            files: vec![Some(note), Some(saved_note.clone())],
            ..Setup::default()
        },
    );

    // A new database, and a group and an entry in it.
    let file = bench.create_database("Example");
    sample::read(&file, |database| {
        assert_eq!(database.root.name(), "Example")
    });
    bench.run(Command::NewGroup);
    bench.type_text("Shopping");
    bench.press("Create");
    bench.press("New entry");
    bench.type_text("An example shop");
    bench.enter("Username", "somebody");
    bench.enter("Address", "https://shop.example");
    bench.press("Generate password");
    bench.press("Use password");
    bench.select_tab("Fields and files");
    bench.press("Add field");
    bench.enter("Name of the field", "Customer number");
    bench.enter("Value of Customer number", "104");
    bench.press("Add attachment…");
    bench.select_tab("One-time code");
    bench.enter("Key or address", "JBSWY3DPEHPK3PXP");
    assert_eq!(bench.page(), Page::EntryEditor);
    bench.press("Save");
    assert_eq!(bench.page(), Page::Main);
    let password = sample::read(&file, |database| {
        let version = &shop(database).current;
        assert_eq!(version.title(), "An example shop");
        assert_eq!(version.text(field_name::USER_NAME), "somebody");
        assert_eq!(version.text(field_name::URL), "https://shop.example");
        assert_eq!(version.text("Customer number"), "104");
        let note = version.attachment("note.txt").unwrap();
        assert_eq!(note.content.data().expose(), b"an invented note");
        assert_eq!(totp::stored(version).unwrap().len(), 2);
        version.text(field_name::PASSWORD).to_owned()
    });
    assert_eq!(password.chars().count(), 20);

    // The attachment comes out as it went in.
    bench.press("Save note.txt as…");
    assert_eq!(std::fs::read(saved_note).unwrap(), b"an invented note");

    // A change, and the version before it back again.
    bench.press("Edit");
    bench.enter("Username", "somebody else");
    bench.press("Save");
    sample::read(&file, |database| {
        assert_eq!(
            shop(database).current.text(field_name::USER_NAME),
            "somebody else"
        );
        assert_eq!(shop(database).earlier_versions().len(), 1);
    });
    bench.press("History (1)");
    assert_eq!(bench.page(), Page::History);
    bench.press("Restore whole version");
    bench.press("Back");
    sample::read(&file, |database| {
        assert_eq!(
            shop(database).current.text(field_name::USER_NAME),
            "somebody"
        );
        assert_eq!(shop(database).current.text(field_name::PASSWORD), password);
        assert_eq!(shop(database).earlier_versions().len(), 2);
    });

    // Search over all groups.
    bench.select("Example");
    assert_eq!(bench.rows(LIST), Vec::<String>::new());
    bench.enter("Search", "EXAMPLE shop");
    bench.select("An example shop");
    bench.enter("Search", "nothing like it");
    assert!(bench.rows(LIST).is_empty() && bench.has("Nothing found."));

    // Locked and unlocked.
    bench.run(Command::Lock);
    assert_eq!(bench.page(), Page::Unlock);
    assert!(!bench.has("Shopping"));
    bench.type_password("Master password", "a wrong password");
    bench.press("Unlock");
    assert_eq!(bench.page(), Page::Unlock);
    assert!(bench.has("The master password or the key file does not match this database."));
    bench.unlock();
    bench.select("Shopping");
    bench.select("An example shop");

    // Into the recycle bin, then away for good.
    bench.run(Command::DeleteEntry);
    assert_eq!(bench.question(), Question::None);
    sample::read(&file, |database| {
        let bin = &database.root.groups[1];
        assert_eq!((bin.name(), bin.entries.len()), ("Recycle bin", 1));
        assert!(database.root.groups[0].entries.is_empty());
    });
    bench.run(Command::EmptyRecycleBin);
    assert_eq!(bench.question(), Question::EmptyRecycleBin);
    bench.press("Empty recycle bin");
    sample::read(&file, |database| {
        assert!(database.root.groups[1].entries.is_empty());
        assert_eq!(database.deleted_objects.as_ref().unwrap().objects.len(), 1);
    });
}
