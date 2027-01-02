//! The program is started once more while it runs (CFG-06). What was asked for
//! appears here, and nothing that the user has begun gets lost.

mod meanwhile;

use std::path::PathBuf;

use keemesh_platform::{Handover, Request};
use slint::{
    ComponentHandle, Model,
    platform::{Key, WindowEvent},
};

use super::{
    bench::{Bench, open_on_shelf},
    sample,
};
use crate::generated::{
    Answer, Command, Dialog, NewDatabase, Page, PathDialog, Preferences, Question, Questions,
    Shell, Support,
};

fn tabs(bench: &Bench) -> Vec<String> {
    let tabs = bench.window.global::<Shell>().get_tabs();
    tabs.iter().map(|tab| tab.title.into()).collect()
}

/// The page, and the name of the tab that is shown.
fn shown(bench: &Bench) -> (Page, Option<String>) {
    let current = bench.window.global::<Shell>().get_current_tab();
    let current = usize::try_from(current).ok();
    (bench.page(), current.map(|index| tabs(bench).remove(index)))
}

fn shows(bench: &Bench, page: Page, tab: &str) -> bool {
    shown(bench) == (page, Some(tab.to_owned()))
}

/// Another database in the folder of the test.
fn another(bench: &Bench, name: &str) -> PathBuf {
    let path = bench.folder.path().join(format!("{name}.kdbx"));
    sample::create(&path, name, |_, _| Ok(()));
    path
}

/// The program with the open database "Example" and a file for "Other".
fn open_beside_other() -> (Bench, PathBuf, PathBuf) {
    let (bench, example) = open_on_shelf(Vec::new());
    let other = another(&bench, "Other");
    (bench, example, other)
}

fn save_by_hand(bench: &Bench) {
    let preferences = bench.window.global::<Preferences>();
    preferences.invoke_set_save_automatically(false);
    bench.settle();
}

fn has_quit(bench: &Bench) -> bool {
    bench.desk.borrow().has_quit()
}

#[test]
fn the_start_page_gives_way_to_the_file() {
    let bench = Bench::new();
    let other = another(&bench, "Other");
    assert!(bench.start_beside(&[&other]));
    assert!(shows(&bench, Page::Unlock, "Other"));
    // The keyboard is where it belongs.
    bench.type_text(sample::PASSWORD);
    bench.press("Unlock");
    assert_eq!(bench.page(), Page::Main);
}

#[test]
fn the_window_comes_to_the_front_with_the_mark_of_the_other_start() {
    let bench = Bench::new();
    assert!(bench.start_beside(&[]));
    let marks = bench.came_to_front.borrow();
    let marks = marks.iter().map(|mark| mark.as_ref().map(|m| m.as_str()));
    assert_eq!(marks.collect::<Vec<_>>(), [Some("a mark")]);
}

#[test]
fn a_start_without_a_file_changes_no_page() {
    let (bench, ..) = open_beside_other();
    bench.run(Command::Preferences);
    assert!(bench.start_beside(&[]));
    assert_eq!(bench.page(), Page::Preferences);
}

#[test]
fn several_files_get_a_tab_each_and_the_last_one_is_shown() {
    let bench = Bench::new();
    let files = [another(&bench, "One"), another(&bench, "Two")];
    assert!(bench.start_beside(&[&files[0], &files[1]]));
    assert_eq!(tabs(&bench), ["One", "Two"]);
    assert!(shows(&bench, Page::Unlock, "Two"));
}

#[test]
fn a_file_that_is_open_already_gets_no_second_tab() {
    let (bench, example, other) = open_beside_other();
    assert!(bench.start_beside(&[&other]));
    assert!(shows(&bench, Page::Unlock, "Other"));
    assert!(bench.start_beside(&[&example]));
    assert!(shows(&bench, Page::Main, "Example"));
    assert_eq!(tabs(&bench), ["Example", "Other"]);
}

#[test]
fn a_locked_database_waits_for_its_password() {
    let (bench, example, _) = open_beside_other();
    bench.run(Command::Lock);
    bench.run(Command::StartPage);
    assert!(bench.start_beside(&[&example]));
    assert!(shows(&bench, Page::Unlock, "Example"));
    assert_eq!(tabs(&bench).len(), 1);
}

#[test]
fn a_password_that_is_being_typed_for_the_same_file_stays() {
    let (bench, example, _) = open_beside_other();
    bench.run(Command::Lock);
    let (begin, end) = sample::PASSWORD.split_at(3);
    bench.type_password("Master password", begin);
    assert!(bench.start_beside(&[&example]));
    bench.type_text(end);
    bench.press("Unlock");
    assert_eq!(bench.page(), Page::Main);
}

#[test]
fn the_editor_keeps_what_was_entered() {
    let (bench, example, other) = open_beside_other();
    bench.press("New entry");
    bench.type_text("Half a");
    // For its own database nothing happens at all: the user goes on typing.
    assert!(bench.start_beside(&[&example]));
    bench.type_text(" title");
    assert_eq!(bench.text_in("Title"), "Half a title");

    assert!(bench.start_beside(&[&other]));
    assert!(shows(&bench, Page::Unlock, "Other"));
    assert_eq!(bench.question(), Question::None);
    bench.select_tab("Example");
    assert_eq!(bench.page(), Page::EntryEditor);
    assert_eq!(bench.text_in("Title"), "Half a title");
    bench.press("Save");
    assert_eq!(sample::titles_in(&example), ["Half a title"]);
}

#[test]
fn a_question_is_answered_first() {
    let (bench, example, other) = open_beside_other();
    bench.press("New entry");
    bench.type_text("One");
    bench.press("Cancel");
    assert_eq!(bench.question(), Question::LeaveEditor);
    assert!(bench.start_beside(&[&other]));
    // The file is there, but the user is still asked the same.
    assert_eq!(bench.question(), Question::LeaveEditor);
    assert!(shows(&bench, Page::EntryEditor, "Example"));
    assert_eq!(tabs(&bench), ["Example", "Other"]);
    bench.press_on_top("Save");
    assert_eq!(sample::titles_in(&example), ["One"]);
    assert!(shows(&bench, Page::Unlock, "Other"));
    // Once only.
    bench.select_tab("Example");
    assert!(shows(&bench, Page::Main, "Example"));
}

#[test]
fn a_dialog_is_finished_first() {
    let (bench, example, other) = open_beside_other();
    bench.run(Command::NewGroup);
    bench.type_text("Half a");
    assert!(bench.start_beside(&[&other]));
    bench.type_text(" group");
    bench.press_on_top("Create");
    sample::read(&example, |database| {
        assert_eq!(database.root.groups[0].name(), "Half a group");
    });
    assert!(shows(&bench, Page::Unlock, "Other"));
}

#[test]
fn a_path_that_is_being_typed_stays() {
    let (bench, _, other) = open_beside_other();
    // There is no dialog of the system, so the program asks for the path.
    bench.window.global::<Shell>().invoke_save_copy();
    bench.settle();
    let path = bench.window.global::<PathDialog>();
    assert!(path.get_open());
    assert!(bench.start_beside(&[&other]));
    assert!(path.get_open());
    assert!(shows(&bench, Page::Main, "Example"));
    path.invoke_cancel();
    bench.settle();
    assert!(shows(&bench, Page::Unlock, "Other"));
}

#[test]
fn a_dialog_that_only_tells_something_gives_way() {
    let (bench, _, other) = open_beside_other();
    bench.run(Command::About);
    let dialog = || bench.window.global::<Shell>().get_dialog();
    assert_eq!(dialog(), Dialog::About);
    assert!(bench.start_beside(&[&other]));
    assert_eq!(dialog(), Dialog::None);
    assert!(shows(&bench, Page::Unlock, "Other"));
}

/// The dialog about supporting the program asks for nothing that would get lost.
#[test]
fn the_dialog_about_support_gives_way() {
    let (bench, _, other) = open_beside_other();
    bench.window.global::<Support>().invoke_open();
    bench.settle();
    let dialog = || bench.window.global::<Shell>().get_dialog();
    assert_eq!(dialog(), Dialog::Support);
    assert!(bench.start_beside(&[&other]));
    assert_eq!(dialog(), Dialog::None);
    assert!(shows(&bench, Page::Unlock, "Other"));
}

#[test]
fn the_form_for_a_new_database_is_finished_first() {
    let bench = Bench::new();
    let other = another(&bench, "Other");
    // Nothing is in it yet.
    bench.press("New database");
    assert!(bench.start_beside(&[&other]));
    assert!(shows(&bench, Page::Unlock, "Other"));

    let more = another(&bench, "More");
    bench.run(Command::StartPage);
    bench.press("New database");
    bench.type_text("Half a");
    assert!(bench.start_beside(&[&more]));
    assert_eq!(bench.page(), Page::NewDatabase);
    bench.type_text(" name");
    let form = bench.window.global::<NewDatabase>();
    assert_eq!(form.get_name(), "Half a name");
    form.invoke_cancel();
    bench.settle();
    assert!(shows(&bench, Page::Unlock, "More"));
}

#[test]
fn whoever_has_created_a_database_goes_on_with_it() {
    let bench = Bench::new();
    let other = another(&bench, "Other");
    bench.press("New database");
    bench.type_password("Master password", sample::PASSWORD);
    assert!(bench.start_beside(&[&other]));
    bench.type_password("Repeat master password", sample::PASSWORD);
    bench.enter("Name", "Mine");
    bench.press("Create");
    assert_eq!(bench.question(), Question::SetUpCentral);
    bench.press("Later");
    assert!(shows(&bench, Page::Main, "Mine"));
    assert_eq!(tabs(&bench), ["Other", "Mine"]);
}

#[test]
fn a_database_that_is_being_closed_stays_open() {
    let (bench, example, _) = open_beside_other();
    save_by_hand(&bench);
    bench.add_entry("One");
    bench.run(Command::CloseTab);
    assert_eq!(bench.question(), Question::UnsavedClose);
    // The tab goes away as soon as the changes are saved, and before that the
    // file is asked for again.
    let questions = bench.window.global::<Questions>();
    questions.invoke_answered(Answer::Yes);
    let request = Request {
        files: vec![example.clone()],
        mark: None,
    };
    let handover = Handover::new(request, |is_taken| assert!(is_taken));
    bench.desk.borrow_mut().further_start(handover);
    bench.settle();
    assert_eq!(sample::titles_in(&example), ["One"]);
    assert!(shows(&bench, Page::Main, "Example"));
}

#[test]
fn a_file_is_open_again_after_the_question_about_closing_it() {
    let (bench, example, _) = open_beside_other();
    save_by_hand(&bench);
    bench.add_entry("One");
    bench.run(Command::CloseTab);
    assert!(bench.start_beside(&[&example]));
    assert_eq!(bench.question(), Question::UnsavedClose);
    bench.press_on_top("Discard");
    assert!(shows(&bench, Page::Unlock, "Example"));
    assert_eq!(sample::titles_in(&example), Vec::<String>::new());
}

#[test]
fn a_further_start_calls_off_the_end() {
    let (bench, example, other) = open_beside_other();
    save_by_hand(&bench);
    bench.add_entry("One");
    assert!(!bench.window.invoke_close_asked());
    assert_eq!(bench.question(), Question::UnsavedQuit);
    assert!(bench.start_beside(&[&other]));
    assert_eq!(bench.question(), Question::None);
    assert!(shows(&bench, Page::Unlock, "Other"));
    assert!(!has_quit(&bench));
    // The next attempt asks again.
    assert!(!bench.window.invoke_close_asked());
    assert_eq!(bench.question(), Question::UnsavedQuit);
    bench.press_on_top("Save");
    assert!(has_quit(&bench));
    assert_eq!(sample::titles_in(&example), ["One"]);
}

#[test]
fn a_program_that_has_ended_takes_nothing_over() {
    let (bench, _, other) = open_beside_other();
    // Everything is settled. The window stays until the configuration is written.
    bench.window.invoke_close_asked();
    assert!(has_quit(&bench));
    assert!(!bench.start_beside(&[&other]));
    assert_eq!(tabs(&bench), ["Example"]);
    assert!(bench.came_to_front.borrow().is_empty());
}

/// For Wayland, `front.rs` closes the window and opens it again.
#[test]
fn a_window_that_was_closed_and_opened_again_is_as_it_was() {
    let (bench, ..) = open_beside_other();
    bench.press("New entry");
    bench.type_text("abef");
    bench.key(Key::LeftArrow);
    bench.key(Key::LeftArrow);
    let window = bench.window.window();
    window.dispatch_event(WindowEvent::PointerExited);
    window.dispatch_event(WindowEvent::WindowActiveChanged(false));
    window.hide().unwrap();
    bench.settle();
    window.show().unwrap();
    window.dispatch_event(WindowEvent::WindowActiveChanged(true));
    bench.redraw();
    bench.type_text("cd");
    assert_eq!(bench.text_in("Title"), "abcdef");
    assert_eq!(bench.page(), Page::EntryEditor);
}
