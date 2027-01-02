//! Another program puts a file of version 3.1 in the place of an open database. What is
//! in it comes into memory, and the file stays as it is until the user has agreed
//! (KDBX-02, DB-09). Changes of the user are not lost, whatever they answer.

use std::{fs, path::PathBuf};

use keemesh_core::model::Value;
use slint::{ComponentHandle, platform::Key};

use super::{
    bench::{Bench, Blocked, LONG, TREE, for_each},
    central::{AFTER_A_SAVE, create_central, state},
    old_format::{
        OLD, ONLY_TO_READ, SHOP, Untouched, can_be_changed, convert_outside, on_shelf, open,
        titles_in, unlock, version_of,
    },
    trouble::{says_not_saved, says_rescued},
};
use crate::generated::{Command, DatabaseSettings, Page, Preferences, Question, Shell};

/// The message that names the copy, as long as the database is open.
const IN_A_COPY: &str = "could not be saved in the database. They are in";

/// An open database of KDBX 4 that the program knows nothing about yet. It lacks the
/// entry that is in [`OLD`].
fn with_new_format() -> (Bench, PathBuf) {
    let (folder, path) = on_shelf();
    fs::write(&path, OLD).unwrap();
    convert_outside(&path, |database| database.root.entries.clear());
    let bench = open(&folder, &path);
    assert_eq!(bench.question(), Question::None);
    assert!(can_be_changed(&bench));
    (bench, path)
}

/// The same with a change of the user, which the other file does not have. The question
/// is open.
fn replaced() -> (Bench, Untouched) {
    let (bench, path) = with_new_format();
    bench.add_entry("Own");
    assert_eq!(titles_in(&path), ["Own"]);
    let untouched = Untouched::put(&path);
    come_back(&bench);
    assert_eq!(bench.question(), Question::ConvertDatabase);
    untouched.check();
    (bench, untouched)
}

fn come_back(bench: &Bench) {
    bench.pass(10);
    bench.window.global::<Shell>().invoke_activity();
    bench.settle();
}

fn sync_now(bench: &Bench) {
    bench.window.global::<DatabaseSettings>().invoke_sync_now();
    bench.settle();
}

fn save_by_hand(bench: &Bench) {
    let settings = bench.window.global::<Preferences>();
    settings.invoke_set_save_automatically(false);
    bench.settle();
}

/// Lets every copy of changes fail.
fn block_copies(bench: &Bench) -> Blocked {
    fs::create_dir_all(bench.folder.path().join("data")).unwrap();
    bench.block_folder("data")
}

/// The copies of changes that must not reach the file.
fn copies(bench: &Bench) -> Vec<PathBuf> {
    let Ok(files) = fs::read_dir(bench.folder.path().join("data")) else {
        return Vec::new();
    };
    let files = files.map(|file| file.unwrap().path());
    let mut copies: Vec<_> = files
        .filter(|file| file.extension().is_some_and(|end| end == "kdbx"))
        .collect();
    copies.sort();
    copies
}

/// There is one copy, with these entries.
#[track_caller]
fn has_copy(bench: &Bench, titles: &[&str]) {
    let copies = copies(bench);
    assert_eq!(copies.len(), 1);
    assert_eq!(version_of(&copies[0]), 4);
    assert_eq!(titles_in(&copies[0]), titles);
}

#[test]
fn what_another_program_has_written_is_saved_after_a_yes() {
    let (bench, untouched) = replaced();
    assert!(bench.has_text("has the old format KDBX 3.1"));
    assert!(bench.has_text("With “Read only” they go into a copy."));
    let rows = bench.rows(TREE);
    assert!(rows.contains(&SHOP.into()) && rows.contains(&"Own".into()));
    bench.press("Convert");
    assert_eq!(version_of(&untouched.path), 4);
    assert_eq!(titles_in(&untouched.path), [SHOP, "Own"]);
    assert!(can_be_changed(&bench));
    assert!(copies(&bench).is_empty());
    // And from now on without a question.
    let untouched = Untouched::put(&untouched.path);
    come_back(&bench);
    assert_eq!(bench.question(), Question::None);
    assert_eq!(version_of(&untouched.path), 4);
    assert_eq!(titles_in(&untouched.path), [SHOP, "Own"]);
}

/// The user has agreed when they opened it, and it has been KDBX 4 since.
#[test]
fn nothing_is_asked_if_the_user_has_agreed_before() {
    let (folder, path) = on_shelf();
    fs::write(&path, OLD).unwrap();
    let bench = open(&folder, &path);
    bench.press("Convert");
    bench.add_entry("Own");
    assert_eq!(version_of(&path), 4);
    Untouched::put(&path);
    bench.add_entry("More");
    assert_eq!(bench.question(), Question::None);
    assert!(!bench.has_text(ONLY_TO_READ));
    assert_eq!(version_of(&path), 4);
    assert_eq!(titles_in(&path), [SHOP, "More", "Own"]);
}

/// The file does not have the change of the user, and it must not get it. So the change
/// goes into a copy at once, and the user is told where it is.
#[test]
fn a_no_puts_the_own_changes_into_a_copy() {
    let (bench, untouched) = replaced();
    bench.press("Read only");
    assert_eq!(bench.question(), Question::None);
    assert!(!can_be_changed(&bench));
    untouched.check();
    has_copy(&bench, &[SHOP, "Own"]);
    assert!(bench.has_text(IN_A_COPY));
    assert!(!says_not_saved(&bench));
    // It is still on the screen, and locking has nothing left to ask.
    assert!(bench.rows(TREE).contains(&"Own".into()));
    bench.run(Command::Lock);
    assert_eq!(
        (bench.question(), bench.page()),
        (Question::None, Page::Unlock)
    );
    assert!(says_rescued(&bench));
    has_copy(&bench, &[SHOP, "Own"]);
    unlock(&bench);
    assert_eq!(bench.question(), Question::ConvertDatabase);
    assert!(!bench.rows(TREE).contains(&"Own".into()));
    untouched.check();
}

/// Who changes their mind before the lock gets the changes into the file after all.
#[test]
fn a_later_yes_saves_what_is_in_the_copy() {
    let (bench, untouched) = replaced();
    bench.press("Read only");
    bench.press("Show…");
    bench.press("Convert…");
    bench.press_on_top("Convert");
    assert_eq!(version_of(&untouched.path), 4);
    assert_eq!(titles_in(&untouched.path), [SHOP, "Own"]);
    bench.press("Done");
    assert!(can_be_changed(&bench));
}

/// The file has everything, so there is nothing to put into a copy.
#[test]
fn a_no_without_own_changes_leaves_no_copy() {
    let (bench, path) = with_new_format();
    let untouched = Untouched::put(&path);
    come_back(&bench);
    assert_eq!(bench.question(), Question::ConvertDatabase);
    assert!(!bench.has_text("With “Read only” they go into a copy."));
    bench.press("Read only");
    assert!(!can_be_changed(&bench));
    assert!(bench.rows(TREE).contains(&SHOP.into()));
    bench.run(Command::CloseTab);
    assert_eq!(
        (bench.question(), bench.page()),
        (Question::None, Page::Start)
    );
    assert!(copies(&bench).is_empty());
    untouched.check();
}

/// A save finds the other file. It writes nothing, and asks.
#[test]
fn a_save_that_finds_the_old_format_asks() {
    let (bench, path) = with_new_format();
    let untouched = Untouched::put(&path);
    bench.add_entry("Own");
    assert_eq!(bench.question(), Question::ConvertDatabase);
    assert!(!says_not_saved(&bench));
    untouched.check();
    bench.press("Convert");
    assert_eq!(version_of(&path), 4);
    assert_eq!(titles_in(&path), [SHOP, "Own"]);
}

/// What is being entered comes first. The question waits for the end of it.
#[test]
fn the_question_does_not_come_over_an_editor() {
    for_each(["Convert", "Read only"], |answer| {
        let (bench, path) = with_new_format();
        bench.press("New entry");
        bench.type_text("Half");
        let untouched = Untouched::put(&path);
        come_back(&bench);
        bench.wait(20);
        assert_eq!(
            (bench.question(), bench.page()),
            (Question::None, Page::EntryEditor)
        );
        bench.press("Save");
        assert_eq!(bench.question(), Question::ConvertDatabase);
        untouched.check();
        bench.press(answer);
        if answer == "Convert" {
            assert_eq!(titles_in(&path), [SHOP, "Half"]);
            assert!(copies(&bench).is_empty());
        } else {
            untouched.check();
            has_copy(&bench, &[SHOP, "Half"]);
        }
    });
}

/// Nobody answers, and the database is locked by time.
#[test]
fn an_automatic_lock_puts_the_changes_into_a_copy() {
    let (bench, untouched) = replaced();
    bench.wait(LONG);
    assert_eq!(
        (bench.question(), bench.page()),
        (Question::None, Page::Unlock)
    );
    assert!(says_rescued(&bench));
    has_copy(&bench, &[SHOP, "Own"]);
    untouched.check();
    unlock(&bench);
    assert_eq!(bench.question(), Question::ConvertDatabase);
}

/// The copy cannot be written. The changes stay in memory, and whoever unlocks the
/// database finds them and the question again.
#[test]
fn a_copy_that_cannot_be_written_keeps_the_changes_in_memory() {
    let (bench, untouched) = replaced();
    let blocked = block_copies(&bench);
    bench.wait(LONG);
    assert_eq!(bench.page(), Page::Unlock);
    assert!(!says_rescued(&bench) && copies(&bench).is_empty());
    drop(blocked);
    unlock(&bench);
    assert_eq!(bench.question(), Question::ConvertDatabase);
    assert!(bench.rows(TREE).contains(&"Own".into()));
    untouched.check();
    bench.press("Convert");
    assert_eq!(titles_in(&untouched.path), [SHOP, "Own"]);
}

/// The same after a "no". The user hears of it, and can try again.
#[test]
fn a_no_whose_copy_fails_is_told() {
    let (bench, untouched) = replaced();
    let blocked = block_copies(&bench);
    bench.press("Read only");
    assert!(says_not_saved(&bench));
    assert!(copies(&bench).is_empty());
    // Closing does not throw anything away without a question.
    bench.run(Command::CloseTab);
    assert_eq!(bench.question(), Question::DiscardChanges);
    bench.key(Key::Escape);
    bench.settle();
    assert_eq!(
        (bench.question(), bench.page()),
        (Question::None, Page::Main)
    );
    drop(blocked);
    bench.press("Try again");
    assert!(!says_not_saved(&bench));
    has_copy(&bench, &[SHOP, "Own"]);
    untouched.check();
    bench.run(Command::CloseTab);
    assert_eq!(bench.page(), Page::Start);
}

/// Leaves a database with changes that the user saves by hand, after another program has
/// put its file there. The user saves, and is asked about the format on the way.
fn leave(leave: impl FnOnce(&Bench), question: Question, answer: &str) -> (Bench, Untouched) {
    let (bench, path) = with_new_format();
    save_by_hand(&bench);
    bench.add_entry("Own");
    let untouched = Untouched::put(&path);
    leave(&bench);
    assert_eq!(bench.question(), question);
    bench.press_on_top("Save");
    assert_eq!(bench.question(), Question::ConvertDatabase);
    untouched.check();
    bench.press(answer);
    assert_eq!(bench.question(), Question::None);
    if answer == "Convert" {
        assert_eq!(version_of(&path), 4);
        assert_eq!(titles_in(&path), [SHOP, "Own"]);
        assert!(copies(&bench).is_empty());
    } else {
        untouched.check();
        has_copy(&bench, &[SHOP, "Own"]);
    }
    (bench, untouched)
}

/// The content is gone from the screen as soon as the user has locked. So nobody can be
/// asked about it, and the changes go into a copy.
#[test]
fn a_lock_that_finds_the_old_format_puts_the_changes_into_a_copy() {
    let (bench, path) = with_new_format();
    save_by_hand(&bench);
    bench.add_entry("Own");
    let untouched = Untouched::put(&path);
    bench.run(Command::Lock);
    assert_eq!(bench.question(), Question::UnsavedLock);
    bench.press_on_top("Save");
    assert_eq!(
        (bench.question(), bench.page()),
        (Question::None, Page::Unlock)
    );
    assert!(says_rescued(&bench));
    untouched.check();
    has_copy(&bench, &[SHOP, "Own"]);
    unlock(&bench);
    assert_eq!(bench.question(), Question::ConvertDatabase);
}

/// The user locks while the question is open.
#[test]
fn a_lock_waits_for_the_answer() {
    for_each(["Convert", "Read only"], |answer| {
        let (bench, untouched) = replaced();
        bench.run(Command::Lock);
        assert_eq!(
            (bench.question(), bench.page()),
            (Question::ConvertDatabase, Page::Main)
        );
        untouched.check();
        bench.press(answer);
        assert_eq!(
            (bench.question(), bench.page()),
            (Question::None, Page::Unlock)
        );
        if answer == "Convert" {
            assert_eq!(titles_in(&untouched.path), [SHOP, "Own"]);
            assert!(!says_rescued(&bench) && copies(&bench).is_empty());
        } else {
            untouched.check();
            assert!(says_rescued(&bench));
            has_copy(&bench, &[SHOP, "Own"]);
        }
    });
}

#[test]
fn closing_goes_on_after_a_yes() {
    let close = |bench: &Bench| bench.run(Command::CloseTab);
    let (bench, _) = leave(close, Question::UnsavedClose, "Convert");
    assert_eq!(bench.page(), Page::Start);
}

#[test]
fn closing_goes_on_after_a_no() {
    let close = |bench: &Bench| bench.run(Command::CloseTab);
    let (bench, _) = leave(close, Question::UnsavedClose, "Read only");
    assert_eq!(bench.page(), Page::Start);
}

#[test]
fn the_program_ends_after_a_yes() {
    let quit = |bench: &Bench| assert!(!bench.window.invoke_close_asked());
    let (bench, _) = leave(quit, Question::UnsavedQuit, "Convert");
    assert!(bench.desk.borrow().has_quit());
}

#[test]
fn the_program_ends_after_a_no() {
    let quit = |bench: &Bench| assert!(!bench.window.invoke_close_asked());
    let (bench, _) = leave(quit, Question::UnsavedQuit, "Read only");
    assert!(bench.desk.borrow().has_quit());
}

/// The window is closed while the question is open. That is no answer, and it does not
/// end the program behind the back of the user.
#[test]
fn closing_the_window_does_not_answer_the_question() {
    let (bench, untouched) = replaced();
    assert!(!bench.window.invoke_close_asked());
    bench.settle();
    assert_eq!(bench.question(), Question::ConvertDatabase);
    assert!(!bench.desk.borrow().has_quit());
    untouched.check();
    bench.press("Convert");
    assert_eq!(titles_in(&untouched.path), [SHOP, "Own"]);
}

/// Another program writes KDBX 4 again, and the database can be changed again without
/// an answer.
#[test]
fn a_file_of_the_new_format_ends_the_restriction() {
    let (bench, untouched) = replaced();
    bench.press("Read only");
    convert_outside(&untouched.path, |database| {
        database.root.entries[0].current.icon = Value::Known(7);
    });
    come_back(&bench);
    assert_eq!(bench.question(), Question::None);
    assert!(can_be_changed(&bench));
    bench.add_entry("More");
    assert_eq!(titles_in(&untouched.path), [SHOP, "More", "Own"]);
    // The next one of the old format is a new question.
    Untouched::put(&untouched.path);
    come_back(&bench);
    assert_eq!(bench.question(), Question::ConvertDatabase);
}

/// A file can only move with everything that is in memory. So it stays where it is as
/// long as it must not get the changes.
#[test]
fn a_file_that_lacks_changes_does_not_move() {
    let (bench, untouched) = replaced();
    bench.press("Read only");
    bench.run(Command::DatabaseSettings);
    let to = bench.folder.path().join("to.kdbx");
    bench.dialog.answer_later(vec![to.clone()]);
    bench.press("Change place…");
    assert!(bench.has("The database has the old format KDBX 3.1 and has to be converted first."));
    assert!(!to.exists());
    untouched.check();
    bench.press("Convert…");
    bench.press_on_top("Convert");
    bench.dialog.answer_later(vec![to.clone()]);
    bench.press("Change place…");
    assert_eq!(titles_in(&to), [SHOP, "Own"]);
}

/// Without an agreement for the local file nothing goes to the central one either, and
/// after it everything does.
#[test]
fn the_sync_waits_for_the_answer() {
    let (bench, path) = with_new_format();
    let shared = bench.folder.path().join("shared");
    fs::create_dir(&shared).unwrap();
    let central = shared.join("Family.kdbx");
    create_central(&bench, &central);
    assert_eq!(state(&bench), "synced");
    bench.press("Done");
    let untouched = Untouched::put(&path);
    let before = fs::read(&central).unwrap();
    come_back(&bench);
    assert_eq!(bench.question(), Question::ConvertDatabase);
    bench.press("Read only");
    sync_now(&bench);
    bench.wait(AFTER_A_SAVE);
    assert_eq!(state(&bench), "old-format");
    assert!(fs::read(&central).unwrap() == before);
    untouched.check();

    bench.run(Command::DatabaseSettings);
    bench.press("Convert…");
    bench.press_on_top("Convert");
    bench.wait(AFTER_A_SAVE);
    assert_eq!(state(&bench), "synced");
    assert_eq!(titles_in(&central), [SHOP]);
}

/// A sync finds the file before anything else does.
#[test]
fn a_sync_that_finds_the_old_format_leads_to_the_question() {
    let (bench, path) = with_new_format();
    let shared = bench.folder.path().join("shared");
    fs::create_dir(&shared).unwrap();
    let central = shared.join("Family.kdbx");
    create_central(&bench, &central);
    bench.press("Done");
    let untouched = Untouched::put(&path);
    sync_now(&bench);
    assert_eq!(bench.question(), Question::ConvertDatabase);
    untouched.check();
    bench.press("Convert");
    bench.wait(AFTER_A_SAVE);
    assert_eq!(state(&bench), "synced");
    assert_eq!(titles_in(&central), [SHOP]);
}
