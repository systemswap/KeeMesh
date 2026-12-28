//! What the user does while something else is going on: a job in another
//! thread, a dialog of the system, another database that waits.

use std::path::Path;

use keemesh_core::{
    kdbx::Attachment,
    model::{Database, Time},
    secret::SecretBytes,
};
use keemesh_platform::testing::TestFolder;
use slint::{ComponentHandle, Model, platform::Key};

use super::{
    bench::{Bench, LONG, open_filled_on_shelf, open_on_shelf},
    sample,
};
use crate::generated::{
    Command, DatabaseRow, Details, EntryEditor, NewDatabase, Page, PathDialog, Question, Shell,
    StartPage, Unlock,
};

/// How long it takes at most until a failed save is tried again.
const RETRY: u64 = 31;

fn listed(bench: &Bench) -> Vec<DatabaseRow> {
    let page = bench.window.global::<StartPage>();
    page.get_databases().iter().collect()
}

fn is_locked(bench: &Bench, name: &str) -> bool {
    let tabs = bench.window.global::<Shell>().get_tabs();
    tabs.iter().find(|tab| tab.title == name).unwrap().locked
}

/// A program with a database that is hidden and waits for its save.
fn waiting() -> (Bench, impl FnOnce()) {
    let (bench, _) = open_on_shelf(Vec::new());
    let blocked = bench.block_folder("shelf");
    bench.add_entry("One");
    bench.run(Command::Lock);
    assert_eq!(bench.page(), Page::Unlock);
    bench.run(Command::StartPage);
    (bench, move || drop(blocked))
}

#[test]
fn a_lock_in_the_background_leaves_the_dialog_of_another_database_alone() {
    let (bench, unblock) = waiting();
    let file = bench.create_database("Other");
    bench.run(Command::NewGroup);
    bench.type_text("Half a");
    unblock();
    bench.wait(RETRY);
    assert!(is_locked(&bench, "Example"));
    bench.type_text(" group");
    bench.press_on_top("Create");
    sample::read(&file, |database| {
        assert_eq!(database.root.groups[0].name(), "Half a group");
    });
}

#[test]
fn a_lock_in_the_background_leaves_the_password_of_another_database_alone() {
    let (bench, unblock) = waiting();
    bench.create_database("Other");
    bench.run(Command::Lock);
    bench.type_password("Master password", sample::PASSWORD);
    unblock();
    bench.wait(RETRY);
    assert!(is_locked(&bench, "Example"));
    bench.press("Unlock");
    assert_eq!(bench.page(), Page::Main);
}

#[test]
fn a_lock_in_the_background_leaves_the_path_for_another_database_alone() {
    let (bench, unblock) = waiting();
    bench.create_database("Other");
    // There is no dialog of the system, so the program asks for the path.
    bench.window.global::<Shell>().invoke_save_copy();
    bench.settle();
    let path = bench.window.global::<PathDialog>();
    assert!(path.get_open());
    unblock();
    bench.wait(RETRY);
    assert!(is_locked(&bench, "Example"));
    assert!(path.get_open());
    bench.key(Key::Escape);
    assert!(!path.get_open());
}

#[test]
fn a_database_that_waits_is_not_shown_as_closed() {
    let (bench, unblock) = waiting();
    let row = listed(&bench).remove(0);
    assert!(row.open && row.unsaved);
    assert!(bench.has("Changes not saved"));
    unblock();
    bench.wait(RETRY);
    let row = listed(&bench).remove(0);
    assert!(!row.open && !row.unsaved);
}

#[test]
fn a_database_does_not_open_after_everything_was_locked() {
    let (bench, _) = open_on_shelf(Vec::new());
    bench.run(Command::Lock);
    bench.type_password("Master password", sample::PASSWORD);
    bench.window.global::<Unlock>().invoke_unlock();
    bench.pass(LONG);
    bench.settle();
    assert_eq!(bench.page(), Page::Unlock);
    assert!(!bench.window.global::<Unlock>().get_busy());
    bench.unlock();
}

#[test]
fn a_new_database_is_locked_if_everything_was_locked_while_it_was_created() {
    let bench = Bench::new();
    bench.press("New database");
    bench.type_text("Example");
    bench.type_password("Master password", sample::PASSWORD);
    bench.type_password("Repeat master password", sample::PASSWORD);
    bench.window.global::<NewDatabase>().invoke_create();
    bench.pass(LONG);
    bench.settle();
    assert_eq!(bench.page(), Page::Unlock);
    assert!(is_locked(&bench, "Example"));
    // Nobody is there who could answer.
    assert_eq!(bench.question(), Question::None);
    bench.unlock();
    bench.run(Command::StartPage);
    assert_eq!(listed(&bench).len(), 1);
}

fn with_attachments(database: &mut Database, now: Time) -> keemesh_core::Result<()> {
    let root = database.root.uuid;
    let usual = sample::usual("One", "user", "", 0);
    sample::entry(database, root, &usual, now, |version| {
        for name in ["first.txt", "second.txt"] {
            let content = SecretBytes::from(name.as_bytes().to_vec());
            version.set_attachment(name, Attachment::new(content, false));
        }
        Ok(())
    })?;
    Ok(())
}

#[test]
fn the_attachment_that_was_pressed_is_saved_whatever_changes_meanwhile() {
    let place = TestFolder::new();
    let files = ["editor", "details"].map(|name| place.path().join(name));
    let answers = files.iter().cloned().map(Some).collect();
    let (bench, _) = open_filled_on_shelf(answers, with_attachments);
    bench.select("One");
    bench.press("Edit");
    let editor = bench.window.global::<EntryEditor>();
    editor.invoke_save_attachment(0);
    editor.invoke_remove_attachment(0);
    bench.settle();
    assert_eq!(std::fs::read(&files[0]).unwrap(), b"first.txt");
    bench.press("Save");

    bench.window.global::<Details>().invoke_save_attachment(0);
    bench.run(Command::DeleteEntry);
    assert_eq!(std::fs::read(&files[1]).unwrap(), b"second.txt");
}

#[test]
fn an_attachment_replaces_a_file_but_never_a_database() {
    let place = TestFolder::new();
    let file = place.path().join("file");
    std::fs::write(&file, b"an old and longer text").unwrap();
    let (bench, path) = open_filled_on_shelf(vec![Some(file.clone())], with_attachments);
    bench.select("One");
    bench.press("Save first.txt as…");
    assert_eq!(std::fs::read(&file).unwrap(), b"first.txt");

    // The dialog of the system is gone, and the program asks for the path.
    bench.press("Save first.txt as…");
    let dialog = bench.window.global::<PathDialog>();
    let link = place.path().join("link");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    for name in [&path, &link] {
        dialog.set_path(name.to_str().unwrap().into());
        dialog.invoke_accept();
        bench.settle();
        assert_eq!(dialog.get_problem(), "write-exists");
    }
    assert_eq!(sample::titles_in(&path), ["One"]);
}

#[test]
fn an_attachment_of_a_database_that_was_locked_is_not_written() {
    let place = TestFolder::new();
    let file = place.path().join("file");
    let (bench, _) = open_filled_on_shelf(vec![Some(file.clone())], with_attachments);
    bench.select("One");
    bench.window.global::<Details>().invoke_save_attachment(0);
    bench.run(Command::Lock);
    assert_eq!(bench.page(), Page::Unlock);
    assert!(!file.exists());
    assert!(bench.has("The database is locked."));
}

/// Starts to write a copy and to end the program at once.
fn copy_and_quit(bench: &Bench, copy: &Path) {
    bench.window.global::<Shell>().invoke_save_copy();
    bench.settle();
    let path = bench.window.global::<PathDialog>();
    path.set_path(copy.to_str().unwrap().into());
    path.invoke_accept();
    assert!(!bench.window.invoke_close_asked());
    assert!(!bench.desk.borrow().has_quit());
    bench.settle();
}

#[test]
fn the_program_finishes_a_copy_before_it_ends() {
    let (bench, _) = open_on_shelf(Vec::new());
    let copy = bench.folder.path().join("copy.kdbx");
    copy_and_quit(&bench, &copy);
    assert!(bench.desk.borrow().has_quit());
    assert_eq!(sample::titles_in(&copy), Vec::<String>::new());
}

#[test]
fn the_program_does_not_end_without_a_word_if_a_copy_fails() {
    let (bench, _) = open_on_shelf(Vec::new());
    let blocked = bench.block_folder("shelf");
    let copy = bench.folder.path().join("shelf/copy.kdbx");
    copy_and_quit(&bench, &copy);
    assert!(!bench.desk.borrow().has_quit());
    assert_eq!(bench.page(), Page::Main);
    assert!(
        bench
            .names()
            .iter()
            .any(|name| name.starts_with("The copy was not saved."))
    );
    drop(blocked);
    bench.window.invoke_close_asked();
    bench.settle();
    assert!(bench.desk.borrow().has_quit());
}
