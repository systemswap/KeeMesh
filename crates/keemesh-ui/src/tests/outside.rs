//! Another program changes the file of an open database (DB-09). Both sides end up
//! in the same file, whoever saves when.

use std::path::Path;

use slint::{ComponentHandle, platform::Key};

use super::{
    bench::{Bench, LONG, TREE, open_on_shelf},
    sample,
};
use crate::generated::{Command, Page, Preferences, Question, Shell};

const MERGED: &str = "KeeMesh has merged both states.";

fn save_by_hand(bench: &Bench) {
    let preferences = bench.window.global::<Preferences>();
    preferences.invoke_set_save_automatically(false);
    bench.settle();
}

/// The user comes back to the window.
fn come_back(bench: &Bench) {
    bench.pass(10);
    bench.window.global::<Shell>().invoke_activity();
    bench.settle();
}

fn titles_in(path: &Path) -> Vec<String> {
    let mut titles = sample::titles_in(path);
    titles.sort();
    titles
}

/// Nothing was saved beside the file, and nothing is left of a save.
fn is_alone(path: &Path) -> bool {
    std::fs::read_dir(path.parent().unwrap()).unwrap().count() == 1
}

#[test]
fn a_change_of_another_program_is_merged() {
    let (bench, path) = open_on_shelf(Vec::new());
    sample::add_outside(&path, "From outside");
    bench.add_entry("One");
    assert_eq!(titles_in(&path), ["From outside", "One"]);
    assert!(is_alone(&path));
    // It is there at once, and the user is told.
    let rows = bench.rows(TREE);
    assert!(rows.contains(&"From outside".into()) && rows.contains(&"One".into()));
    assert!(bench.has_text(MERGED));
    bench.press("Close message");
    assert!(!bench.has_text(MERGED));
    bench.add_entry("Two");
    assert!(!bench.has_text(MERGED));
    assert_eq!(titles_in(&path), ["From outside", "One", "Two"]);
}

/// Without a change of the user. The file has everything and stays as it is.
#[test]
fn coming_back_to_the_window_shows_what_another_program_has_written() {
    let (bench, path) = open_on_shelf(Vec::new());
    sample::add_outside(&path, "From outside");
    let file = std::fs::read(&path).unwrap();
    come_back(&bench);
    assert!(bench.rows(TREE).contains(&"From outside".into()));
    assert!(bench.has_text(MERGED));
    assert_eq!(std::fs::read(&path).unwrap(), file);
    // One message is enough.
    sample::add_outside(&path, "Once more");
    come_back(&bench);
    assert!(bench.rows(TREE).contains(&"Once more".into()));
    assert_eq!(bench.all("Close message").len(), 1);
}

/// Whoever saves by hand decides when the file is written.
#[test]
fn what_waits_for_the_user_is_not_saved_by_a_look() {
    let (bench, path) = open_on_shelf(Vec::new());
    save_by_hand(&bench);
    bench.add_entry("One");
    sample::add_outside(&path, "From outside");
    let file = std::fs::read(&path).unwrap();
    come_back(&bench);
    let rows = bench.rows(TREE);
    assert!(rows.contains(&"From outside".into()) && rows.contains(&"One".into()));
    assert_eq!(std::fs::read(&path).unwrap(), file);
    assert!(bench.window.global::<Shell>().get_unsaved());
    bench.run(Command::Save);
    assert_eq!(titles_in(&path), ["From outside", "One"]);
    assert!(!bench.window.global::<Shell>().get_unsaved());
}

/// One press on "Save" is enough, although the save finds another file first.
#[test]
fn a_save_by_hand_merges() {
    let (bench, path) = open_on_shelf(Vec::new());
    save_by_hand(&bench);
    bench.add_entry("One");
    sample::add_outside(&path, "From outside");
    bench.run(Command::Save);
    assert_eq!(titles_in(&path), ["From outside", "One"]);
    assert!(bench.has_text(MERGED) && is_alone(&path));
    assert!(!bench.window.global::<Shell>().get_unsaved());
}

/// Nobody is there, and something is being entered.
#[test]
fn an_automatic_lock_merges_with_what_is_in_the_editor() {
    let (bench, path) = open_on_shelf(Vec::new());
    bench.press("New entry");
    bench.type_text("Half an entry");
    sample::add_outside(&path, "From outside");
    bench.wait(LONG);
    assert_eq!(
        (bench.question(), bench.page()),
        (Question::None, Page::Unlock)
    );
    assert_eq!(titles_in(&path), ["From outside", "Half an entry"]);
    assert!(is_alone(&path) && bench.has_text(MERGED));
    assert!(!bench.has_text("From outside") && !bench.has_text("Half an entry"));
    bench.unlock();
    let rows = bench.rows(TREE);
    assert!(rows.contains(&"From outside".into()));
    assert!(rows.contains(&"Half an entry".into()));
}

/// Leaves a database with changes that are not saved, after another program has
/// changed its file. The user saves when they are asked.
fn leave_after_a_change_outside(leave: impl FnOnce(&Bench), question: Question) -> Bench {
    let (bench, path) = open_on_shelf(Vec::new());
    save_by_hand(&bench);
    bench.add_entry("One");
    sample::add_outside(&path, "From outside");
    leave(&bench);
    assert_eq!(bench.question(), question);
    bench.key(Key::Return);
    bench.settle();
    assert_eq!(titles_in(&path), ["From outside", "One"]);
    assert!(is_alone(&path));
    bench
}

#[test]
fn a_lock_merges_as_well() {
    let lock = |bench: &Bench| bench.run(Command::Lock);
    let bench = leave_after_a_change_outside(lock, Question::UnsavedLock);
    assert_eq!(bench.page(), Page::Unlock);
    assert!(bench.has_text(MERGED));
}

#[test]
fn closing_merges_as_well() {
    let close = |bench: &Bench| bench.run(Command::CloseTab);
    let bench = leave_after_a_change_outside(close, Question::UnsavedClose);
    assert_eq!(bench.page(), Page::Start);
}

#[test]
fn the_end_of_the_program_merges_as_well() {
    let quit = |bench: &Bench| assert!(!bench.window.invoke_close_asked());
    let bench = leave_after_a_change_outside(quit, Question::UnsavedQuit);
    assert!(bench.desk.borrow().has_quit());
}

/// What is being entered belongs to the user until they save it.
#[test]
fn what_is_being_entered_survives_a_merge() {
    let (bench, path) = open_on_shelf(Vec::new());
    bench.add_entry("One");
    bench.press("Edit");
    bench.enter("Username", "half a na");
    sample::add_outside(&path, "From outside");
    come_back(&bench);
    assert_eq!(bench.page(), Page::EntryEditor);
    assert_eq!(bench.text_in("Username"), "half a na");
    bench.press("Save");
    assert_eq!(titles_in(&path), ["From outside", "One"]);
    let user = sample::read(&path, |database| {
        let mut entries = database.root.entries.iter();
        let one = entries.find(|entry| entry.current.title() == "One");
        let user = one.unwrap().current.field("UserName");
        user.map(|user| user.value.expose().to_owned())
    });
    assert_eq!(user.as_deref(), Some("half a na"));
}

/// Another database has taken the place of the file. Nothing is written until the
/// user changes something, and then beside it.
#[test]
fn a_file_that_cannot_be_merged_is_pointed_out() {
    let (bench, path) = open_on_shelf(Vec::new());
    sample::create_other(&path);
    come_back(&bench);
    assert!(bench.has_text("KeeMesh cannot merge both states."));
    assert!(is_alone(&path));
    bench.add_entry("One");
    assert!(!bench.has_text("KeeMesh cannot merge both states."));
    assert!(bench.has_text("KeeMesh could not merge both states."));
    assert!(!is_alone(&path));
}
