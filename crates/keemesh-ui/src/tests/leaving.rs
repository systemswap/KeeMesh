//! Questions before something is lost or deleted (UI-28, DB-08a, UI-15).

use std::path::Path;

use slint::{ComponentHandle, Model, platform::Key};

use super::{bench::Bench, sample};
use crate::generated::{Command, Page, Preferences, Question, Shell, TabInfo};

fn save_by_hand(bench: &Bench) {
    bench
        .window
        .global::<Preferences>()
        .invoke_set_save_automatically(false);
    bench.settle();
}

fn tabs(bench: &Bench) -> Vec<TabInfo> {
    bench.window.global::<Shell>().get_tabs().iter().collect()
}

#[test]
fn an_editor_with_changes_is_not_left_without_a_question() {
    let bench = Bench::new();
    let file = bench.create_database("Example");
    // Without a change nothing is asked.
    bench.press("New entry");
    bench.key(Key::Escape);
    assert_eq!(
        (bench.question(), bench.page()),
        (Question::None, Page::Main)
    );

    bench.press("New entry");
    bench.type_text("One");
    bench.key(Key::Escape);
    assert_eq!(bench.question(), Question::LeaveEditor);
    bench.key(Key::Escape);
    assert_eq!(
        (bench.question(), bench.page()),
        (Question::None, Page::EntryEditor)
    );
    // The user goes on typing where the question came up.
    bench.type_text(" more");
    assert_eq!(bench.text_in("Title"), "One more");
    // Enter saves.
    bench.press("Cancel");
    bench.key(Key::Return);
    assert_eq!(
        (bench.question(), bench.page()),
        (Question::None, Page::Main)
    );
    assert_eq!(sample::titles_in(&file), ["One more"]);

    bench.press("New entry");
    bench.type_text("Two");
    bench.press("Cancel");
    bench.press("Discard");
    assert_eq!(bench.page(), Page::Main);
    assert_eq!(sample::titles_in(&file), ["One more"]);
}

#[test]
fn closing_a_tab_and_the_program_ask_about_the_editor_too() {
    let bench = Bench::new();
    let file = bench.create_database("Example");
    bench.press("New entry");
    bench.type_text("One");
    assert!(!bench.window.invoke_close_asked());
    assert_eq!(bench.question(), Question::LeaveEditor);
    bench.key(Key::Escape);
    assert_eq!(bench.page(), Page::EntryEditor);
    // The program goes on as if nothing had been asked.
    bench.type_text(" more");
    bench.run(Command::CloseTab);
    assert_eq!(bench.question(), Question::LeaveEditor);
    bench.key(Key::Return);
    assert_eq!(bench.page(), Page::Start);
    assert_eq!(sample::titles_in(&file), ["One more"]);
}

#[test]
fn an_editor_that_cannot_be_saved_yet_stays_open() {
    let bench = Bench::new();
    let file = bench.create_database("Example");
    bench.press("New entry");
    bench.type_text("One");
    bench.select_tab("Fields and files");
    bench.press("Add field");
    bench.enter("Value of New field", "a value");
    bench.run(Command::CloseTab);
    bench.key(Key::Return);
    // The place of the mistake is shown.
    assert_eq!(
        (bench.question(), bench.page()),
        (Question::None, Page::EntryEditor)
    );
    assert!(bench.has("Enter a name."));
    bench.enter("Name of the field", "Number");
    bench.press("Save");
    assert_eq!(sample::titles_in(&file), ["One"]);
}

#[test]
fn saving_by_hand_marks_the_tab_and_asks_before_locking() {
    let bench = Bench::new();
    let file = bench.create_database("Example");
    save_by_hand(&bench);
    bench.add_entry("One");
    assert!(tabs(&bench)[0].unsaved && bench.is_enabled("Save"));
    assert_eq!(sample::titles_in(&file), Vec::<String>::new());
    bench.control_key('s');
    assert!(!tabs(&bench)[0].unsaved && !bench.is_enabled("Save"));
    assert_eq!(sample::titles_in(&file), ["One"]);

    bench.add_entry("Two");
    bench.run(Command::Lock);
    assert_eq!(bench.question(), Question::UnsavedLock);
    bench.key(Key::Escape);
    assert_eq!(
        (bench.question(), bench.page()),
        (Question::None, Page::Main)
    );
    assert!(tabs(&bench)[0].unsaved);
    bench.run(Command::Lock);
    bench.press("Discard");
    assert_eq!(bench.page(), Page::Unlock);
    assert_eq!(sample::titles_in(&file), ["One"]);

    bench.unlock();
    assert!(!bench.has("Two"));
    bench.add_entry("Three");
    bench.run(Command::CloseTab);
    assert_eq!(bench.question(), Question::UnsavedClose);
    bench.key(Key::Return);
    assert_eq!(bench.page(), Page::Start);
    assert_eq!(sample::titles_in(&file), ["One", "Three"]);
}

#[test]
fn switching_automatic_saving_on_saves_what_waits() {
    let bench = Bench::new();
    let file = bench.create_database("Example");
    save_by_hand(&bench);
    bench.add_entry("One");
    bench
        .window
        .global::<Preferences>()
        .invoke_set_save_automatically(true);
    bench.settle();
    assert_eq!(sample::titles_in(&file), ["One"]);
}

#[test]
fn the_program_asks_about_every_database_before_it_ends() {
    let bench = Bench::new();
    save_by_hand(&bench);
    let mut files = Vec::new();
    for name in ["First", "Second", "Third"] {
        bench.run(Command::StartPage);
        files.push(bench.create_database(name));
        bench.add_entry(name);
    }
    let name = || {
        bench
            .window
            .global::<crate::generated::Questions>()
            .get_name()
    };
    let has_quit = || bench.desk.borrow().has_quit();
    assert!(!bench.window.invoke_close_asked());
    assert_eq!(
        (bench.question(), name().as_str()),
        (Question::UnsavedQuit, "First")
    );
    bench.press("Discard");
    assert_eq!(name(), "Second");
    // The answer for one database is none for the next, and a second Enter
    // must not hit "Discard" again.
    bench.key(Key::Escape);
    assert_eq!(bench.question(), Question::None);
    assert!(!has_quit());
    // Nothing was thrown away: the end was called off.
    assert_eq!(
        tabs(&bench)
            .iter()
            .filter(|tab| tab.unsaved && !tab.locked)
            .count(),
        3
    );

    assert!(!bench.window.invoke_close_asked());
    bench.press("Discard");
    bench.key(Key::Return);
    assert_eq!(name(), "Third");
    assert_eq!(sample::titles_in(&files[1]), ["Second"]);
    bench.key(Key::Return);
    assert!(has_quit());
    assert!(bench.window.invoke_close_asked());
    assert_eq!(sample::titles_in(&files[0]), Vec::<String>::new());
    assert_eq!(sample::titles_in(&files[2]), ["Third"]);
}

#[test]
fn deleting_for_good_asks_and_enter_goes_back() {
    let bench = Bench::new();
    let file = bench.create_database("Example");
    bench.add_entry("One");
    bench.key(Key::Delete);
    assert_eq!(bench.question(), Question::None);
    assert_eq!(sample::titles_in(&file), Vec::<String>::new());
    bench.select("Recycle bin");
    bench.select("One");
    bench.key(Key::Delete);
    assert_eq!(bench.question(), Question::DeleteEntryForGood);
    bench.key(Key::Return);
    assert_eq!(bench.question(), Question::None);
    let left = |file: &Path| sample::read(file, |database| database.root.groups[0].entries.len());
    assert_eq!(left(&file), 1);
    bench.key(Key::Delete);
    bench.press("Delete for good");
    assert_eq!(left(&file), 0);
}

#[test]
fn never_locking_takes_a_confirmation() {
    let bench = Bench::new();
    bench.run(Command::Preferences);
    let locks = || {
        bench
            .window
            .global::<Preferences>()
            .get_locks_automatically()
    };
    bench
        .window
        .global::<Preferences>()
        .invoke_set_locks_automatically(false);
    bench.settle();
    assert_eq!(bench.question(), Question::NeverLock);
    bench.key(Key::Return);
    assert!(locks());
    bench
        .window
        .global::<Preferences>()
        .invoke_set_locks_automatically(false);
    bench.settle();
    bench.press("Never lock");
    assert!(!locks());
}
