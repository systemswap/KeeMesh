//! The further start comes while this program is busy with something else: a
//! save, a sync, its end, or a dialog of the system.

use std::{
    path::Path,
    sync::{Arc, mpsc::channel},
};

use keemesh_platform::testing::TestFolder;
use slint::ComponentHandle;

use super::{Handover, Request, another, has_quit, open_beside_other, shows, tabs};
use crate::{
    generated::{
        Command, Compact, CompactMenu, DatabaseSettings, DateOwner, DatePicker, EntryEditor,
        NewDatabase, Page, Question,
    },
    tests::{
        bench::{Bench, Setup},
        central::{create_central, state},
        fingers::PHONE,
        sample,
    },
};

/// Starts the program once more. Unlike with [`Bench::start_beside`], what runs
/// in this one has not ended yet when it learns of it.
fn start_in_between(bench: &Bench, file: &Path) {
    let request = Request {
        files: vec![file.to_owned()],
        mark: None,
    };
    let (sender, answers) = channel();
    let handover = Handover::new(request, move |is_taken| sender.send(is_taken).unwrap());
    bench.desk.borrow_mut().further_start(handover);
    assert_eq!(answers.try_recv(), Ok(true));
}

#[test]
fn a_save_that_runs_comes_to_its_end() {
    let (bench, example, other) = open_beside_other();
    bench.press("New entry");
    bench.type_text("One");
    bench.start_to_press("Save");
    assert!(bench.desk.borrow().is_busy());
    start_in_between(&bench, &other);
    bench.settle();
    assert!(shows(&bench, Page::Unlock, "Other"));
    assert_eq!(sample::titles_in(&example), ["One"]);
    bench.select_tab("Example");
    assert!(shows(&bench, Page::Main, "Example"));
    bench.add_entry("Two");
    assert_eq!(sample::titles_in(&example), ["One", "Two"]);
}

#[test]
fn a_sync_that_runs_comes_to_its_end() {
    let (bench, example, other) = open_beside_other();
    let shared = bench.folder.path().join("shared");
    std::fs::create_dir(&shared).unwrap();
    let central = shared.join("Family.kdbx");
    create_central(&bench, &central);
    bench.press("Done");
    bench.add_entry("One");
    let page = bench.window.global::<DatabaseSettings>();
    page.invoke_sync_now();
    assert!(page.get_sync().syncing);
    start_in_between(&bench, &other);
    bench.settle();
    assert!(shows(&bench, Page::Unlock, "Other"));
    for file in [&example, &central] {
        assert_eq!(sample::titles_in(file), ["One"]);
    }
    bench.select_tab("Example");
    assert_eq!(state(&bench), "synced");
}

#[test]
fn a_database_that_is_being_unlocked_opens_in_its_tab() {
    let (bench, _, other) = open_beside_other();
    bench.run(Command::Lock);
    bench.type_password("Master password", sample::PASSWORD);
    bench.start_to_press("Unlock");
    start_in_between(&bench, &other);
    bench.settle();
    assert!(shows(&bench, Page::Unlock, "Other"));
    bench.select_tab("Example");
    assert!(shows(&bench, Page::Main, "Example"));
}

/// The window waits for the last save before it closes.
#[test]
fn the_end_is_called_off_while_it_waits_for_a_save() {
    let (bench, example, other) = open_beside_other();
    bench.press("New entry");
    bench.type_text("One");
    bench.start_to_press("Save");
    assert!(!bench.window.invoke_close_asked());
    assert!(!has_quit(&bench));
    start_in_between(&bench, &other);
    bench.settle();
    assert!(!has_quit(&bench));
    assert!(shows(&bench, Page::Unlock, "Other"));
    assert_eq!(sample::titles_in(&example), ["One"]);
    // The database is still open.
    bench.select_tab("Example");
    assert!(shows(&bench, Page::Main, "Example"));
}

/// It belongs to a field, and the other database has an editor with the same field.
#[test]
fn the_calendar_of_one_editor_does_not_stay_above_another_one() {
    let (bench, example, other) = open_beside_other();
    let begin = |title: &str| {
        bench.press("New entry");
        bench.type_text(title);
        let editor = bench.window.global::<EntryEditor>();
        editor.invoke_set_expires(true);
        bench.settle();
    };
    begin("One");
    assert!(bench.start_beside(&[&other]));
    bench.unlock();
    begin("Two");
    bench.click_at(&bench.all("Expiry date")[0], 1);
    let owner = || bench.window.global::<DatePicker>().get_owner();
    assert_ne!(owner(), DateOwner::None);
    assert!(bench.start_beside(&[&example]));
    assert!(shows(&bench, Page::EntryEditor, "Example"));
    assert_eq!(owner(), DateOwner::None);
    assert_eq!(bench.text_in("Title"), "One");
    bench.select_tab("Other");
    assert_eq!(bench.text_in("Title"), "Two");
}

#[test]
fn a_menu_does_not_stay_above_the_other_page() {
    let (bench, _, other) = open_beside_other();
    bench.resize(PHONE);
    let compact = bench.window.global::<Compact>();
    compact.invoke_open_menu(CompactMenu::More);
    bench.settle();
    assert_eq!(compact.get_menu(), CompactMenu::More);
    assert!(bench.start_beside(&[&other]));
    assert!(shows(&bench, Page::Unlock, "Other"));
    assert_eq!(compact.get_menu(), CompactMenu::None);
}

#[test]
fn the_note_before_the_first_use_is_confirmed_first() {
    let setup = Setup {
        is_first_start: true,
        ..Setup::default()
    };
    let bench = Bench::with(Arc::new(TestFolder::new()), setup);
    let other = another(&bench, "Other");
    assert!(bench.start_beside(&[&other]));
    assert_eq!(bench.question(), Question::FirstNote);
    bench.press_on_top("Understood");
    assert_eq!(bench.question(), Question::None);
    assert!(shows(&bench, Page::Unlock, "Other"));
}

/// The form is still empty, but what the user chooses in the dialog of the
/// system belongs to it.
#[test]
fn the_form_for_a_new_database_waits_for_the_dialog_of_the_system() {
    let bench = Bench::new();
    let other = another(&bench, "Other");
    let chosen = bench.folder.path().join("Mine.kdbx");
    bench.press("New database");
    bench.dialog.answer_later(vec![chosen.clone()]);
    bench.start_to_press("Choose…");
    start_in_between(&bench, &other);
    bench.settle();
    assert_eq!(bench.page(), Page::NewDatabase);
    let form = bench.window.global::<NewDatabase>();
    assert_eq!(form.get_path(), chosen.to_str().unwrap());
    form.invoke_cancel();
    bench.settle();
    assert!(shows(&bench, Page::Unlock, "Other"));
}

#[test]
fn whoever_empties_the_form_for_a_new_database_goes_on_with_it() {
    let bench = Bench::new();
    let other = another(&bench, "Other");
    bench.press("New database");
    bench.type_text("Half");
    assert!(bench.start_beside(&[&other]));
    bench.enter("Name", "");
    assert_eq!(bench.page(), Page::NewDatabase);
    bench.enter("Name", "Mine");
    assert_eq!(bench.page(), Page::NewDatabase);
    assert_eq!(tabs(&bench), ["Other"]);
    // What was asked for is not forgotten.
    bench.window.global::<NewDatabase>().invoke_cancel();
    bench.settle();
    assert!(shows(&bench, Page::Unlock, "Other"));
}
