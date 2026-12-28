//! A lock that could not save. Nothing is to be seen, nothing is lost, and
//! the master password brings everything back (SEC-02, SEC-03).

use std::path::PathBuf;

use keemesh_platform::testing::TestFolder;
use slint::{ComponentHandle, Model, platform::Key};

use super::{
    bench::{Bench, Blocked, LONG, open_on_shelf},
    sample,
    trouble::{says_not_saved, says_rescued},
};
use crate::generated::{Command, Page, Question, Shell, StartPage, Unlock};

/// How long it takes at most until a failed save is tried again.
const RETRY: u64 = 31;

fn says_waiting(bench: &Bench) -> bool {
    bench
        .names()
        .iter()
        .any(|name| name.starts_with("Your last changes could not be saved."))
}

/// Whether the database is still in memory although it is not shown.
fn is_in_memory(bench: &Bench) -> bool {
    bench.run(Command::StartPage);
    let page = bench.window.global::<StartPage>();
    let row = page.get_databases().iter().next().unwrap();
    bench.select_tab("Example");
    row.unsaved
}

/// A program with an entry that cannot be saved, locked by hand.
fn hidden(files: Vec<Option<PathBuf>>) -> (Bench, PathBuf, Blocked) {
    let (bench, path) = open_on_shelf(files);
    let blocked = bench.block_folder("shelf");
    bench.add_entry("One");
    bench.run(Command::Lock);
    assert_hidden(&bench);
    (bench, path, blocked)
}

#[track_caller]
fn assert_hidden(bench: &Bench) {
    assert_eq!(
        (bench.question(), bench.page()),
        (Question::None, Page::Unlock)
    );
    assert!(!bench.has("One") && says_waiting(bench));
    assert!(is_in_memory(bench));
}

#[test]
fn the_password_brings_every_change_back() {
    let (bench, path, blocked) = hidden(Vec::new());
    bench.unlock();
    assert!(bench.has("One") && says_not_saved(&bench));
    bench.add_entry("Two");
    drop(blocked);
    bench.press("Try again");
    assert_eq!(sample::titles_in(&path), ["One", "Two"]);
    // It locks as usual again.
    bench.run(Command::Lock);
    assert!(!says_waiting(&bench) && !is_in_memory(&bench));
}

#[test]
fn a_wrong_password_neither_shows_nor_loses_anything() {
    let (bench, path, blocked) = hidden(Vec::new());
    for wrong in ["wrong", ""] {
        bench.type_password("Master password", wrong);
        bench.press("Unlock");
        assert_ne!(bench.window.global::<Unlock>().get_problem(), "");
        assert_hidden(&bench);
    }
    bench.unlock();
    assert!(bench.has("One"));
    drop(blocked);
    bench.press("Try again");
    assert_eq!(sample::titles_in(&path), ["One"]);
}

#[test]
fn it_locks_as_soon_as_the_changes_are_in_the_file() {
    let (bench, path, blocked) = hidden(Vec::new());
    bench.press("Save again");
    assert_hidden(&bench);
    drop(blocked);
    // The user is typing the password when that happens.
    let half = sample::PASSWORD.len() / 2;
    bench.type_password("Master password", &sample::PASSWORD[..half]);
    bench.wait(RETRY);
    assert!(!says_waiting(&bench));
    assert_eq!(sample::titles_in(&path), ["One"]);
    bench.type_text(&sample::PASSWORD[half..]);
    bench.press("Unlock");
    assert_eq!(bench.page(), Page::Main);
    assert!(bench.has("One") && !says_not_saved(&bench));
}

#[test]
fn a_save_that_ends_while_the_password_is_checked_does_not_lock() {
    let (bench, path, blocked) = hidden(Vec::new());
    drop(blocked);
    bench.type_password("Master password", sample::PASSWORD);
    bench.window.global::<Shell>().invoke_retry_save();
    bench.window.global::<Unlock>().invoke_unlock();
    bench.settle();
    assert_eq!(bench.page(), Page::Main);
    assert!(bench.has("One") && !says_not_saved(&bench));
    assert_eq!(sample::titles_in(&path), ["One"]);
    bench.add_entry("Two");
    assert_eq!(sample::titles_in(&path), ["One", "Two"]);
}

#[test]
fn a_save_that_ends_during_the_check_of_a_wrong_password_locks_after_it() {
    let (bench, path, blocked) = hidden(Vec::new());
    drop(blocked);
    bench.type_password("Master password", "wrong");
    bench.window.global::<Shell>().invoke_retry_save();
    bench.window.global::<Unlock>().invoke_unlock();
    bench.settle();
    // The answer to the password is still there.
    assert_eq!(bench.window.global::<Unlock>().get_problem(), "wrong-key");
    assert!(!says_waiting(&bench) && !is_in_memory(&bench));
    assert_eq!(sample::titles_in(&path), ["One"]);
}

#[test]
fn whoever_comes_back_during_an_automatic_lock_finds_everything() {
    let (bench, path) = open_on_shelf(Vec::new());
    std::fs::create_dir_all(bench.folder.path().join("data")).unwrap();
    let blocked = (bench.block_folder("shelf"), bench.block_folder("data"));
    bench.add_entry("One");
    bench.wait(LONG);
    assert_hidden(&bench);
    // The copy in the data folder is possible now, and while it is being
    // written the password is checked.
    drop(blocked.1);
    bench.type_password("Master password", sample::PASSWORD);
    bench.pass(RETRY);
    bench.window.global::<Unlock>().invoke_unlock();
    bench.settle();
    assert_eq!(bench.page(), Page::Main);
    assert!(bench.has("One") && says_not_saved(&bench));
    drop(blocked.0);
    bench.press("Try again");
    assert_eq!(sample::titles_in(&path), ["One"]);
}

#[test]
fn a_copy_in_another_place_is_possible_without_the_password() {
    let place = TestFolder::new();
    let copy = place.path().join("copy.kdbx");
    let (bench, _, blocked) = hidden(vec![Some(copy.clone())]);
    bench.press("Save copy as…");
    assert_eq!(sample::titles_in(&copy), ["One"]);
    // The file of the database still does not have the change.
    assert_hidden(&bench);
    drop(blocked);
}

#[test]
fn discarding_takes_a_second_step_and_enter_goes_back() {
    let (bench, path, blocked) = hidden(Vec::new());
    bench.press("Discard changes…");
    assert_eq!(bench.question(), Question::DiscardChanges);
    bench.key(Key::Return);
    assert_hidden(&bench);
    bench.press("Discard changes…");
    bench.press("Discard changes");
    drop(blocked);
    assert!(!says_waiting(&bench) && !is_in_memory(&bench));
    bench.unlock();
    assert!(!bench.has("One"));
    assert_eq!(sample::titles_in(&path), Vec::<String>::new());
}

#[test]
fn the_program_does_not_end_with_a_hidden_database_without_a_question() {
    let (bench, path, blocked) = hidden(Vec::new());
    let has_quit = || bench.desk.borrow().has_quit();
    // It is also asked when another page is shown.
    bench.run(Command::StartPage);
    for back in [Key::Return, Key::Escape] {
        assert!(!bench.window.invoke_close_asked());
        bench.settle();
        assert_eq!(bench.question(), Question::DiscardChanges);
        // It says how much would be lost.
        let names = bench.names();
        let text = names
            .iter()
            .find(|name| name.starts_with("What you have changed in “Example” since "));
        assert!(text.is_some(), "{names:?}");
        bench.key(back);
        assert!(!has_quit());
        assert_hidden(&bench);
    }
    assert!(!bench.window.invoke_close_asked());
    bench.settle();
    bench.press("Discard changes");
    assert!(has_quit());
    drop(blocked);
    assert_eq!(sample::titles_in(&path), Vec::<String>::new());
}

#[test]
fn the_end_of_the_program_saves_a_hidden_database() {
    let (bench, path, blocked) = hidden(Vec::new());
    drop(blocked);
    assert!(!bench.window.invoke_close_asked());
    bench.settle();
    assert_eq!(bench.question(), Question::None);
    assert!(bench.desk.borrow().has_quit());
    assert_eq!(sample::titles_in(&path), ["One"]);
}

#[test]
fn closing_the_tab_of_a_hidden_database_asks_or_saves() {
    let (bench, path, blocked) = hidden(Vec::new());
    bench.run(Command::CloseTab);
    assert_eq!(bench.question(), Question::DiscardChanges);
    bench.key(Key::Return);
    assert_hidden(&bench);
    drop(blocked);
    bench.run(Command::CloseTab);
    assert_eq!(
        (bench.question(), bench.page()),
        (Question::None, Page::Start)
    );
    assert_eq!(sample::titles_in(&path), ["One"]);
}

#[test]
fn the_time_puts_the_changes_of_a_hidden_database_into_a_copy() {
    let (bench, _, blocked) = hidden(Vec::new());
    bench.wait(LONG);
    assert_eq!(bench.page(), Page::Unlock);
    assert!(says_rescued(&bench) && !is_in_memory(&bench));
    drop(blocked);
}

#[test]
fn changes_that_can_go_nowhere_stay_in_memory_until_they_can() {
    let (bench, path) = open_on_shelf(Vec::new());
    std::fs::create_dir_all(bench.folder.path().join("data")).unwrap();
    let blocked = (bench.block_folder("shelf"), bench.block_folder("data"));
    bench.add_entry("One");
    bench.wait(LONG);
    // Nothing is to be seen, but nobody may believe that all is well.
    assert_hidden(&bench);
    // Neither the time nor the end of the program throws them away.
    bench.wait(LONG);
    assert!(!bench.window.invoke_close_asked());
    bench.settle();
    assert!(!bench.desk.borrow().has_quit());
    assert_eq!(bench.question(), Question::DiscardChanges);
    bench.key(Key::Escape);
    assert_hidden(&bench);

    drop(blocked);
    bench.wait(RETRY);
    assert_eq!(sample::titles_in(&path), ["One"]);
    assert!(!says_waiting(&bench) && !is_in_memory(&bench));
}

#[test]
fn what_was_in_the_editor_is_hidden_with_the_rest() {
    let (bench, path) = open_on_shelf(Vec::new());
    let blocked = bench.block_folder("shelf");
    bench.press("New entry");
    bench.type_text("One");
    bench.run(Command::Lock);
    assert_hidden(&bench);
    bench.unlock();
    assert!(bench.has("One"));
    drop(blocked);
    bench.press("Try again");
    assert_eq!(sample::titles_in(&path), ["One"]);
}
