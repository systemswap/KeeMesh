//! Changes that an automatic lock could only put into a copy are not forgotten, also
//! where the configuration cannot be written (SEC-03).

use std::path::PathBuf;

use slint::{ComponentHandle, Model};

use super::{
    bench::{Bench, LONG, open_on_shelf, start_again},
    sample,
    trouble::says_rescued,
};
use crate::generated::{Command, Page, Question, Shell, StartPage, Topic};

/// What the message says that is not on the page of the locked database.
const ON_START: &str = "could not be saved when the database was locked";

/// An automatic lock while neither the database nor the configuration can be written.
/// Both can be written again afterwards. Returns the copy.
fn rescue_without_a_trace() -> (Bench, PathBuf) {
    let (bench, _) = open_on_shelf(Vec::new());
    let blocked = (bench.block_folder("shelf"), bench.block_folder("config"));
    bench.add_entry("One");
    bench.wait(LONG);
    // Locking is worth more than waiting for the configuration.
    assert_eq!(bench.page(), Page::Unlock);
    assert!(says_rescued(&bench));
    drop(blocked);
    let copy = bench.folder.path().join("data/Example (KeeMesh 1).kdbx");
    assert_eq!(sample::titles_in(&copy), ["One"]);
    (bench, copy)
}

fn listed(bench: &Bench) -> usize {
    let page = bench.window.global::<StartPage>();
    page.get_databases().row_count()
}

/// Opens the database and not its copy, which has the same name in the list.
fn open_original(bench: &Bench) {
    let page = bench.window.global::<StartPage>();
    let databases = page.get_databases();
    let row = databases
        .iter()
        .position(|row| row.path.ends_with("Example.kdbx"));
    page.invoke_open(i32::try_from(row.expect("in the list")).expect("a short list"));
    bench.settle();
}

#[test]
fn a_rescued_copy_that_could_not_be_noted_is_not_forgotten() {
    let (bench, copy) = rescue_without_a_trace();
    start_again(&bench.folder, |bench| {
        assert!(bench.has_text(ON_START));
        bench.press("Example");
        assert!(says_rescued(bench));
        bench.unlock();
        assert!(bench.has_text(ON_START));
        bench.press("Open this file");
        bench.unlock();
        assert_eq!(bench.page(), Page::Main);
        assert!(bench.has("One"));
    });
    // Nobody has closed the message.
    start_again(&bench.folder, |bench| {
        assert!(bench.has_text(ON_START));
        bench.press("Close message");
        assert!(!bench.has_text(ON_START));
    });
    start_again(&bench.folder, |bench| {
        assert!(!bench.has_text(ON_START));
        open_original(bench);
        assert!(!says_rescued(bench));
    });
    assert!(copy.exists());
}

/// The configuration still cannot be written. What the user has closed stays closed.
#[test]
fn a_message_about_a_copy_can_be_closed_without_the_configuration() {
    let (bench, _) = rescue_without_a_trace();
    let _blocked = bench.block_folder("config");
    start_again(&bench.folder, |bench| {
        assert!(bench.has_text(ON_START));
        // The other one is about the configuration and comes back with every attempt.
        let shown = bench.window.global::<Shell>().get_notices();
        let about_copy = shown
            .iter()
            .position(|notice| notice.topic == Topic::Rescued);
        let button = &bench.all("Close message")[about_copy.expect("is shown")];
        button.invoke_accessible_default_action();
        bench.settle();
        assert!(!bench.has_text(ON_START));
    });
    start_again(&bench.folder, |bench| assert!(!bench.has_text(ON_START)));
}

/// The database is opened together with the program, before the copy is found.
#[test]
fn the_page_of_the_locked_database_tells_of_a_copy_that_was_found() {
    let (bench, _) = rescue_without_a_trace();
    start_again(&bench.folder, |bench| {
        let path = bench.folder.path().join("shelf/Example.kdbx");
        bench.desk.borrow_mut().open_at_start(path);
        bench.settle();
        assert!(says_rescued(bench));
    });
}

/// The question names the copy. Afterwards nobody speaks of it any more, and the
/// database does not come back to the list.
#[test]
fn a_database_that_was_taken_from_the_list_stays_away() {
    let (bench, copy) = rescue_without_a_trace();
    start_again(&bench.folder, |bench| {
        assert_eq!(listed(bench), 1);
        bench.window.global::<StartPage>().invoke_remove(0);
        bench.settle();
        assert_eq!(bench.question(), Question::RemoveDatabase);
        assert!(bench.has_text("There is also a copy"));
        bench.press("Remove from the list");
        assert_eq!(listed(bench), 0);
    });
    start_again(&bench.folder, |bench| assert_eq!(listed(bench), 0));
    assert!(copy.exists());
}

/// A copy that the configuration knows is told once and not twice.
#[test]
fn a_copy_is_told_once() {
    let (bench, _) = open_on_shelf(Vec::new());
    let blocked = bench.block_folder("shelf");
    bench.add_entry("One");
    bench.wait(LONG);
    drop(blocked);
    start_again(&bench.folder, |bench| {
        assert_eq!(bench.all("Close message").len(), 1);
        bench.press("Example");
        bench.unlock();
        assert_eq!(bench.all("Close message").len(), 1);
        bench.press("Close message");
        bench.run(Command::CloseTab);
        assert_eq!(bench.page(), Page::Start);
        assert!(!bench.has_text(ON_START));
    });
}
