//! Taking a database out of the list, with or without its file (DB-10).
//! Nothing goes away without a question that names it.

use std::path::{Path, PathBuf};

use keemesh_platform::testing::TestFolder;
use slint::{ComponentHandle, Model, platform::Key};

use super::{
    bench::{Bench, LONG, Setup, start_again},
    sample,
};
use crate::generated::{Command, Page, Question, Questions, Shell, StartPage};

struct Shelf {
    bench: Bench,
    path: PathBuf,
    /// The folder that is the trash.
    trash: PathBuf,
}

/// A locked database that is in the list, seen from the start page.
fn listed(has_trash: bool) -> Shelf {
    let folder = std::sync::Arc::new(TestFolder::new());
    let [shelf, trash] = ["shelf", "trash"].map(|name| folder.path().join(name));
    for new in [&shelf, &trash] {
        std::fs::create_dir(new).unwrap();
    }
    let path = shelf.join("Example.kdbx");
    sample::create(&path, "Example", |_, _| Ok(()));
    let setup = Setup {
        trash: has_trash.then(|| trash.clone()),
        ..Setup::default()
    };
    let bench = Bench::with(folder, setup);
    bench.desk.borrow_mut().open_at_start(path.clone());
    bench.settle();
    bench.unlock();
    bench.run(Command::Lock);
    bench.run(Command::StartPage);
    Shelf { bench, path, trash }
}

fn rows(bench: &Bench) -> usize {
    let page = bench.window.global::<StartPage>();
    page.get_databases().row_count()
}

fn tabs(bench: &Bench) -> usize {
    bench.window.global::<Shell>().get_tabs().row_count()
}

fn says(bench: &Bench, part: &str) -> bool {
    bench.names().iter().any(|name| name.contains(part))
}

/// Goes to the question about the file.
#[track_caller]
fn ask_about_file(bench: &Bench) {
    bench.window.global::<StartPage>().invoke_remove(0);
    bench.settle();
    assert_eq!(bench.question(), Question::RemoveDatabase);
    bench.press("Delete the file as well…");
}

#[track_caller]
fn assert_untouched(shelf: &Shelf) {
    assert_eq!(shelf.bench.question(), Question::None);
    assert_eq!(rows(&shelf.bench), 1);
    assert_eq!(sample::titles_in(&shelf.path), Vec::<String>::new());
}

#[test]
fn the_file_stays_if_only_the_list_is_meant() {
    let shelf = listed(true);
    let bench = &shelf.bench;
    let page = bench.window.global::<StartPage>();
    page.invoke_remove(0);
    bench.settle();
    // Enter is "Back".
    bench.key(Key::Return);
    assert_untouched(&shelf);
    page.invoke_remove(0);
    bench.settle();
    bench.press("Remove from the list");
    assert_eq!(rows(bench), 0);
    assert!(shelf.path.exists());
}

#[test]
fn the_file_goes_to_the_trash_after_a_question_that_names_it() {
    let shelf = listed(true);
    let bench = &shelf.bench;
    for back in [Key::Return, Key::Escape] {
        ask_about_file(bench);
        assert_eq!(bench.question(), Question::TrashFile);
        assert!(says(bench, shelf.path.to_str().unwrap()) && says(bench, "Last changed: "));
        assert!(says(bench, "the file disappears there as well"));
        bench.key(back);
        assert_untouched(&shelf);
    }
    ask_about_file(bench);
    bench.press("Move to trash");
    assert_eq!((bench.question(), rows(bench)), (Question::None, 0));
    assert!(!shelf.path.exists());
    assert!(shelf.trash.join("Example.kdbx").exists());
    // The tab that waited for the password is gone as well.
    assert_eq!((bench.page(), tabs(bench)), (Page::Start, 0));
    start_again(&bench.folder, |bench| assert_eq!(rows(bench), 0));
}

#[test]
fn without_a_trash_there_is_a_second_question() {
    let shelf = listed(false);
    let bench = &shelf.bench;
    for back in [Key::Return, Key::Escape] {
        ask_about_file(bench);
        bench.press("Move to trash");
        assert_eq!(bench.question(), Question::DeleteFileForGood);
        assert!(says(bench, "There is no trash for this file"));
        assert!(says(bench, shelf.path.to_str().unwrap()));
        bench.key(back);
        assert_untouched(&shelf);
    }
    ask_about_file(bench);
    bench.press("Move to trash");
    bench.press("Delete for good");
    assert!(!shelf.path.exists());
    assert_eq!(rows(bench), 0);
}

#[test]
fn a_link_and_its_file_are_both_named_and_the_link_stays() {
    let shelf = listed(true);
    let bench = &shelf.bench;
    let real = shelf.path.with_file_name("Real.kdbx");
    std::fs::rename(&shelf.path, &real).unwrap();
    std::os::unix::fs::symlink(&real, &shelf.path).unwrap();
    ask_about_file(bench);
    assert_eq!(bench.question(), Question::TrashLinkedFile);
    for path in [&shelf.path, &real] {
        assert!(says(bench, path.to_str().unwrap()));
    }
    bench.key(Key::Return);
    assert_untouched(&shelf);
    ask_about_file(bench);
    bench.press("Move to trash");
    assert!(!real.exists() && shelf.path.symlink_metadata().is_ok());
    assert!(shelf.trash.join("Real.kdbx").exists());
}

#[test]
fn the_file_of_an_open_database_is_not_deleted() {
    let shelf = listed(true);
    let bench = &shelf.bench;
    bench.select_tab("Example");
    bench.unlock();
    // Also under another name.
    let link = shelf.path.with_file_name("Link.kdbx");
    std::os::unix::fs::symlink(&shelf.path, &link).unwrap();
    bench.desk.borrow_mut().open_at_start(link);
    bench.unlock();
    bench.run(Command::Lock);
    bench.run(Command::StartPage);
    assert_eq!(rows(bench), 2);
    for row in 0..2 {
        bench.window.global::<StartPage>().invoke_remove(row);
        bench.settle();
        bench.press("Delete the file as well…");
        assert_eq!((bench.question(), rows(bench)), (Question::None, 2));
        assert!(says(bench, "The database is open. Close it first."));
    }
    assert!(shelf.path.exists());
}

#[test]
fn a_file_that_has_changed_or_is_protected_stays() {
    let shelf = listed(true);
    let bench = &shelf.bench;
    ask_about_file(bench);
    sample::create_other(&shelf.path);
    let other = std::fs::read(&shelf.path).unwrap();
    bench.press("Move to trash");
    assert!(says(
        bench,
        "Another program has changed the file in the meantime."
    ));
    assert_eq!(std::fs::read(&shelf.path).unwrap(), other);
    assert_eq!(rows(bench), 1);

    let mut permissions = std::fs::metadata(&shelf.path).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&shelf.path, permissions).unwrap();
    ask_about_file(bench);
    assert_eq!(bench.question(), Question::None);
    assert!(says(bench, "You have no permission to delete it"));
    assert_eq!((shelf.path.exists(), rows(bench)), (true, 1));
}

#[test]
fn a_file_that_is_not_there_has_no_second_way() {
    let shelf = listed(true);
    let bench = &shelf.bench;
    let page = bench.window.global::<StartPage>();
    // It goes away while the question is open.
    page.invoke_remove(0);
    bench.settle();
    let elsewhere = shelf.path.with_file_name("Elsewhere.kdbx");
    std::fs::rename(&shelf.path, elsewhere).unwrap();
    bench.press("Delete the file as well…");
    assert_eq!((bench.question(), rows(bench)), (Question::None, 0));
    assert!(says(bench, "was not there any more"));

    bench.desk.borrow_mut().open_at_start(shelf.path.clone());
    sample::create(&shelf.path, "Example", |_, _| Ok(()));
    bench.unlock();
    std::fs::remove_file(&shelf.path).unwrap();
    bench.run(Command::CloseTab);
    page.invoke_remove(0);
    bench.settle();
    assert_eq!(bench.question(), Question::RemoveMissingDatabase);
    assert!(!bench.has("Delete the file as well…"));
}

#[test]
fn nobody_deletes_anything_after_everything_was_locked() {
    let shelf = listed(true);
    let bench = &shelf.bench;
    bench.create_database("Other");
    bench.run(Command::StartPage);
    ask_about_file(bench);
    assert_eq!(bench.question(), Question::TrashFile);
    bench.wait(LONG);
    assert_eq!((bench.question(), rows(bench)), (Question::None, 2));
    // An answer that comes too late has nothing to answer.
    let questions = bench.window.global::<Questions>();
    questions.invoke_answered(crate::generated::Answer::Yes);
    bench.settle();
    assert!(shelf.path.exists());
}

#[test]
fn a_copy_with_changes_is_mentioned_before_it_is_forgotten() {
    let shelf = listed(true);
    let bench = &shelf.bench;
    bench.select_tab("Example");
    bench.unlock();
    let blocked = bench.block_folder("shelf");
    bench.add_entry("One");
    bench.wait(LONG);
    drop(blocked);
    bench.run(Command::StartPage);
    bench.window.global::<StartPage>().invoke_remove(0);
    bench.settle();
    assert!(says(bench, "There is also a copy with changes"));
    let copy = bench.window.global::<Questions>().get_rescued();
    assert_eq!(sample::titles_in(Path::new(copy.as_str())), ["One"]);
    bench.press("Delete the file as well…");
    bench.press("Move to trash");
    assert!(Path::new(copy.as_str()).exists() && !shelf.path.exists());
}
