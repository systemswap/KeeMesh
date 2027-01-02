//! What a save has done while nobody was there to read it: the last one before a tab
//! is closed, before the program ends, or after an automatic lock (DB-09).

use std::path::Path;

use slint::{ComponentHandle, platform::Key};

use super::{
    bench::{Bench, LONG, open_on_shelf, start_again},
    sample,
};
use crate::generated::{Command, Page, Preferences, Question};

const BESIDE: &str = "could not merge both states. It was not overwritten";
const MERGED: &str = "KeeMesh has merged both states.";
const RECREATED: &str = "was gone and has been written again.";

/// Changes a database whose user saves by hand, and lets another program change the
/// file as well. Then the user leaves and saves when they are asked.
fn leave(outside: fn(&Path), leave: impl FnOnce(&Bench), question: Question) -> Bench {
    let (bench, path) = open_on_shelf(Vec::new());
    let preferences = bench.window.global::<Preferences>();
    preferences.invoke_set_save_automatically(false);
    bench.settle();
    bench.add_entry("One");
    outside(&path);
    leave(&bench);
    assert_eq!(bench.question(), question);
    bench.key(Key::Return);
    bench.settle();
    bench
}

fn close(bench: &Bench) {
    bench.run(Command::CloseTab);
}

fn quit(bench: &Bench) {
    assert!(!bench.window.invoke_close_asked());
}

fn add_outside(path: &Path) {
    sample::add_outside(path, "From outside");
}

fn delete(path: &Path) {
    std::fs::remove_file(path).unwrap();
}

/// Another database is in the file now, so nothing can be merged. The message names
/// both files, and the program is ended after it was read.
#[test]
fn a_second_file_from_the_last_save_is_explained_at_the_next_start() {
    let bench = leave(sample::create_other, quit, Question::UnsavedQuit);
    assert!(bench.desk.borrow().has_quit());
    start_again(&bench.folder, |bench| {
        assert!(bench.has_text(BESIDE) && bench.has_text("Example (KeeMesh 1).kdbx"));
        // It belongs to one database and is not in the way of the other one.
        bench.press("Example");
        assert!(!bench.has_text(BESIDE));
        bench.run(Command::StartPage);
        assert!(bench.has_text(BESIDE));
        bench.press("Example (KeeMesh 1)");
        assert_eq!(bench.page(), Page::Unlock);
        assert!(bench.has_text(BESIDE));
        bench.unlock();
        assert!(bench.has_text(BESIDE));
    });
    // Nobody has closed it.
    start_again(&bench.folder, |bench| {
        assert!(bench.has_text(BESIDE));
        bench.press("Close message");
        assert!(!bench.has_text(BESIDE));
    });
    start_again(&bench.folder, |bench| {
        assert!(!bench.has_text(BESIDE));
        bench.press("Example (KeeMesh 1)");
        bench.unlock();
        assert!(!bench.has_text(BESIDE));
    });
}

#[test]
fn a_second_file_from_the_save_of_a_closed_tab_is_explained() {
    let bench = leave(sample::create_other, close, Question::UnsavedClose);
    assert_eq!(bench.page(), Page::Start);
    assert!(bench.has_text(BESIDE));
    bench.press("Close message");
    assert!(!bench.has_text(BESIDE));
}

#[test]
fn a_merge_before_the_end_is_told_at_the_next_start() {
    let bench = leave(add_outside, quit, Question::UnsavedQuit);
    start_again(&bench.folder, |bench| {
        assert!(bench.has_text(MERGED));
        bench.press("Example");
        bench.unlock();
        assert!(bench.has_text(MERGED));
        bench.press("Close message");
        bench.run(Command::CloseTab);
        assert_eq!(bench.page(), Page::Start);
        assert!(!bench.has_text(MERGED));
    });
}

#[test]
fn a_file_that_was_written_again_is_told_at_the_next_start() {
    let bench = leave(delete, quit, Question::UnsavedQuit);
    start_again(&bench.folder, |bench| assert!(bench.has_text(RECREATED)));
}

/// The program is not even ended in order: the computer loses its power in the night.
#[test]
fn what_an_automatic_lock_has_done_is_told_at_the_next_start() {
    let (bench, path) = open_on_shelf(Vec::new());
    bench.press("New entry");
    bench.type_text("Half an entry");
    sample::create_other(&path);
    bench.wait(LONG);
    assert_eq!(bench.page(), Page::Unlock);
    assert!(bench.has_text(BESIDE));
    start_again(&bench.folder, |bench| assert!(bench.has_text(BESIDE)));
}

/// Who has read it in the window is not told once more.
#[test]
fn a_merge_before_the_eyes_of_the_user_is_told_once() {
    let (bench, path) = open_on_shelf(Vec::new());
    sample::add_outside(&path, "From outside");
    bench.add_entry("One");
    assert!(bench.has_text(MERGED));
    bench.run(Command::CloseTab);
    assert_eq!(bench.page(), Page::Start);
    assert!(!bench.has_text(MERGED));
}
