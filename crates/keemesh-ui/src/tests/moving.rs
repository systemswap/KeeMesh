//! The file of an open database moves to another place. Whatever comes in
//! between, the next start of the program finds a complete database.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use keemesh_platform::testing::TestFolder;
use slint::{ComponentHandle, Model, platform::Key};

use super::{
    bench::{Bench, LONG, Setup, start_again},
    central::{AFTER_A_SAVE, create_central, state},
    sample,
};
use crate::generated::{
    Command, DatabaseSettings, Page, Preferences, Question, Questions, Shell, StartPage, Topic,
};

/// An open database with one entry, and the folder to which it moves.
struct Place {
    bench: Bench,
    from: PathBuf,
    to: PathBuf,
}

impl Place {
    fn new() -> Self {
        Self::with_trash(true)
    }

    fn with_trash(has_trash: bool) -> Self {
        let folder = Arc::new(TestFolder::new());
        let path = |name| folder.path().join(name);
        for name in ["shelf", "new", "shared", "trash"] {
            fs::create_dir(path(name)).unwrap();
        }
        let from = path("shelf").join("Example.kdbx");
        let to = path("new").join("Family.kdbx");
        sample::create(&from, "Example", |_, _| Ok(()));
        let setup = Setup {
            trash: has_trash.then(|| path("trash")),
            ..Setup::default()
        };
        let bench = Bench::with(folder, setup);
        bench.desk.borrow_mut().open_at_start(from.clone());
        bench.settle();
        bench.unlock();
        bench.add_entry("Mail");
        Self { bench, from, to }
    }

    /// The same with a central file that is in sync.
    fn synced() -> (Self, PathBuf) {
        let place = Self::new();
        let central = place.folder("shared").join("Family.kdbx");
        create_central(&place.bench, &central);
        assert_eq!(state(&place.bench), "synced");
        (place, central)
    }

    fn folder(&self, name: &str) -> PathBuf {
        self.bench.folder.path().join(name)
    }

    fn page(&self) -> DatabaseSettings<'_> {
        self.bench.window.global::<DatabaseSettings>()
    }

    fn shown_path(&self) -> String {
        self.page().get_path().into()
    }

    /// Moves the file, up to the first question or to the end.
    fn move_file(&self) {
        self.bench.run(Command::DatabaseSettings);
        self.bench.dialog.answer_later(vec![self.to.clone()]);
        self.bench.press("Change place…");
    }

    /// Begins, and stops as soon as `is_so_far`. The job that runs then has not
    /// reported its end yet.
    fn move_until(&self, is_so_far: impl Fn(&Self) -> bool) {
        self.bench.run(Command::DatabaseSettings);
        self.bench.dialog.answer_later(vec![self.to.clone()]);
        self.page().invoke_relocate();
        let start = std::time::Instant::now();
        while !is_so_far(self) {
            assert!(start.elapsed().as_secs() < 60);
            self.bench.window.invoke_job_ended();
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
    }

    fn move_until_copying(&self) {
        self.move_until(|place| place.page().get_moving());
    }

    /// The session has the new file, and the configuration is being written.
    fn move_until_noting(&self) {
        self.move_until(|place| Path::new(&place.shown_path()) == place.to);
    }

    fn topics(&self) -> Vec<Topic> {
        let notices = self.bench.window.global::<Shell>().get_notices();
        notices.iter().map(|notice| notice.topic).collect()
    }

    /// Whether the next start of the program opens this file with these entries.
    #[track_caller]
    fn assert_found_again(&self, path: &Path, titles: &[&str]) {
        assert_eq!(sample::titles_in(path), titles);
        let path = path.to_owned();
        start_again(&self.bench.folder, move |bench| {
            let page = bench.window.global::<StartPage>();
            let rows: Vec<_> = page.get_databases().iter().collect();
            assert_eq!(rows.len(), 1);
            page.invoke_open(0);
            bench.settle();
            bench.unlock();
            bench.run(Command::DatabaseSettings);
            let settings = bench.window.global::<DatabaseSettings>();
            assert_eq!(Path::new(settings.get_path().as_str()), path);
        });
    }

    /// Nothing has happened, and the database goes on where it was.
    #[track_caller]
    fn assert_as_before(&self) {
        assert_eq!(Path::new(&self.shown_path()), self.from);
        assert!(!self.page().get_moving());
        assert_eq!(self.bench.question(), Question::None);
        self.bench.press("Done");
        self.bench.add_entry("Bank");
        self.assert_found_again(&self.from, &["Mail", "Bank"]);
    }

    fn files(&self, folder: &str) -> Vec<String> {
        let entries = fs::read_dir(self.folder(folder)).unwrap();
        let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<_> = names.collect();
        names.sort();
        names
    }
}

/// Another program saves a new entry.
fn change_outside(path: &Path) {
    sample::add_outside(path, "From outside");
}

#[test]
fn the_database_goes_on_at_the_new_place_and_the_former_file_goes_to_the_trash() {
    let (place, central) = Place::synced();
    let bench = &place.bench;
    place.move_file();
    // It is still open, and only now there is a question.
    assert_eq!(bench.page(), Page::DatabaseSettings);
    assert_eq!(Path::new(&place.shown_path()), place.to);
    assert_eq!(bench.question(), Question::FormerFile);
    for path in [&place.from, &place.to] {
        assert!(bench.has_text(&path.to_string_lossy()));
        assert_eq!(sample::titles_in(path), ["Mail"]);
    }
    // The dialog has suggested the same name in the same folder.
    let request = bench.dialog.requests().pop().unwrap();
    assert_eq!(request.file_name.as_deref(), Some("Example.kdbx"));
    assert_eq!(request.folder.as_deref(), place.from.parent());
    // Enter is what the program suggests.
    bench.key(Key::Return);
    assert_eq!(bench.question(), Question::None);
    assert_eq!(place.files("shelf"), [""; 0]);
    assert_eq!(place.files("trash"), ["Example.kdbx"]);
    assert_eq!(place.topics(), []);

    // The central file is still the same one.
    bench.press("Done");
    bench.add_entry("Bank");
    bench.wait(AFTER_A_SAVE);
    assert_eq!(state(bench), "synced");
    assert_eq!(sample::titles_in(&central), ["Mail", "Bank"]);
    place.assert_found_again(&place.to, &["Mail", "Bank"]);
    // A name that was the one of the file follows it.
    let tabs = bench.window.global::<Shell>().get_tabs();
    assert_eq!(tabs.row_data(0).unwrap().title, "Family");
}

#[test]
fn the_former_file_stays_if_the_user_keeps_it() {
    let place = Place::new();
    place.move_file();
    place.bench.press("Keep it");
    assert_eq!(place.files("shelf"), ["Example.kdbx"]);
    assert_eq!(place.files("trash"), [""; 0]);
    assert_eq!(place.topics(), []);
    place.assert_found_again(&place.to, &["Mail"]);
}

#[test]
fn without_a_trash_keeping_the_former_file_is_suggested() {
    let place = Place::with_trash(false);
    let bench = &place.bench;
    place.move_file();
    bench.press("Move to trash");
    assert_eq!(bench.question(), Question::FormerFileForGood);
    bench.key(Key::Return);
    assert_eq!(bench.question(), Question::None);
    assert_eq!(place.files("shelf"), ["Example.kdbx"]);
}

#[test]
fn without_a_trash_the_former_file_is_deleted_after_a_second_question() {
    let place = Place::with_trash(false);
    place.move_file();
    place.bench.press("Move to trash");
    place.bench.press("Delete for good");
    assert_eq!(place.files("shelf"), [""; 0]);
    place.assert_found_again(&place.to, &["Mail"]);
}

#[test]
fn a_file_at_the_new_place_is_never_replaced() {
    let place = Place::new();
    let bench = &place.bench;
    fs::write(&place.to, b"mine").unwrap();
    place.move_file();
    assert_eq!(bench.question(), Question::OtherName);
    let free = place.to.with_file_name("Family 2.kdbx");
    assert!(bench.has_text(&free.to_string_lossy()));
    bench.press("Back");
    assert_eq!(fs::read(&place.to).unwrap(), b"mine");
    assert_eq!(Path::new(&place.shown_path()), place.from);

    place.move_file();
    bench.key(Key::Return);
    assert_eq!(bench.question(), Question::FormerFile);
    bench.key(Key::Return);
    assert_eq!(fs::read(&place.to).unwrap(), b"mine");
    assert_eq!(place.files("new"), ["Family 2.kdbx", "Family.kdbx"]);
    place.assert_found_again(&free, &["Mail"]);
}

#[test]
fn a_former_file_that_others_use_becomes_the_central_file() {
    let place = Place::new();
    let bench = &place.bench;
    fs::create_dir(place.folder("shelf").join(".stfolder")).unwrap();
    place.move_file();
    assert_eq!(bench.question(), Question::FormerFileAsCentral);
    bench.key(Key::Return);
    assert_eq!(state(bench), "synced");
    let sync = place.page().get_sync();
    assert_eq!(Path::new(sync.path.as_str()), place.from);
    bench.press("Done");
    bench.add_entry("Bank");
    bench.wait(AFTER_A_SAVE);
    assert_eq!(sample::titles_in(&place.from), ["Mail", "Bank"]);
    assert_eq!(place.files("trash"), [""; 0]);
}

#[test]
fn a_former_file_that_others_use_can_go_to_the_trash() {
    let place = Place::new();
    fs::create_dir(place.folder("shelf").join(".stfolder")).unwrap();
    place.move_file();
    place.bench.press("Move to trash");
    assert_eq!(place.files("trash"), ["Example.kdbx"]);
    assert!(!place.page().get_sync().has_central);
}

#[test]
fn a_former_file_that_others_use_stays_beside_a_central_file() {
    let (place, central) = Place::synced();
    let bench = &place.bench;
    fs::create_dir(place.folder("shelf").join(".stfolder")).unwrap();
    place.move_file();
    assert_eq!(bench.question(), Question::SharedFormerFile);
    // Keeping it is suggested.
    bench.key(Key::Return);
    assert_eq!(place.files("shelf"), [".stfolder", "Example.kdbx"]);
    let sync = place.page().get_sync();
    assert_eq!(Path::new(sync.path.as_str()), central);
}

#[test]
fn the_former_file_goes_on_if_the_settings_cannot_be_saved() {
    let (place, central) = Place::synced();
    let bench = &place.bench;
    let blocked = bench.block_folder("config");
    place.move_file();
    assert!(place.topics().contains(&Topic::NotMoved));
    assert_eq!(bench.question(), Question::None);
    // Both files are complete. The settings can have the name of either one.
    assert_eq!(sample::titles_in(&place.to), ["Mail"]);
    assert_eq!(place.files("trash"), [""; 0]);
    drop(blocked);
    place.assert_as_before();
    bench.wait(AFTER_A_SAVE);
    assert_eq!(sample::titles_in(&central), ["Mail", "Bank"]);
    assert_eq!(sample::titles_in(&place.to), ["Mail"]);
}

#[test]
fn a_change_waits_until_the_settings_know_the_place() {
    // Saved at the new place, it would be missing where the settings lead to.
    let place = Place::new();
    let bench = &place.bench;
    bench.select("Mail");
    let blocked = bench.block_folder("config");
    place.move_until_noting();
    bench.window.global::<Shell>().invoke_back();
    bench.run(Command::DeleteEntry);
    assert!(place.topics().contains(&Topic::NotMoved));
    drop(blocked);
    assert_eq!(sample::titles_in(&place.from), [""; 0]);
    assert_eq!(sample::titles_in(&place.to), ["Mail"]);
    bench.run(Command::DatabaseSettings);
    assert_eq!(Path::new(&place.shown_path()), place.from);
}

#[test]
fn a_former_file_that_has_changed_leads_to_no_question() {
    let place = Place::new();
    place.move_until_noting();
    change_outside(&place.from);
    place.bench.settle();
    assert_eq!(place.bench.question(), Question::None);
    assert_eq!(place.topics(), [Topic::FormerFileChanged]);
    assert_eq!(sample::titles_in(&place.from), ["Mail", "From outside"]);
}

#[test]
fn a_former_file_that_changes_during_the_question_is_not_deleted() {
    let place = Place::new();
    place.move_file();
    change_outside(&place.from);
    place.bench.press("Move to trash");
    assert_eq!(place.topics(), [Topic::FormerFileChanged]);
    assert_eq!(sample::titles_in(&place.from), ["Mail", "From outside"]);
    assert_eq!(place.files("trash"), [""; 0]);
    place.assert_found_again(&place.to, &["Mail"]);
}

#[test]
fn a_file_that_has_changed_before_is_not_copied() {
    let place = Place::new();
    change_outside(&place.from);
    place.move_file();
    assert_eq!(place.page().get_place_problem(), "file-changed");
    assert_eq!(place.files("new"), [""; 0]);
    assert_eq!(Path::new(&place.shown_path()), place.from);
    assert_eq!(sample::titles_in(&place.from), ["Mail", "From outside"]);
}

#[test]
fn a_lock_while_the_file_is_copied_calls_it_off() {
    let place = Place::new();
    let bench = &place.bench;
    place.move_until_copying();
    bench.run(Command::Lock);
    assert_eq!(bench.page(), Page::Unlock);
    assert_eq!(place.files("new"), [""; 0]);
    bench.unlock();
    bench.run(Command::DatabaseSettings);
    place.assert_as_before();
}

#[test]
fn closing_while_the_file_is_copied_calls_it_off() {
    let place = Place::new();
    place.move_until_copying();
    place.bench.run(Command::CloseTab);
    assert_eq!(place.bench.page(), Page::Start);
    assert_eq!(place.files("new"), [""; 0]);
    place.assert_found_again(&place.from, &["Mail"]);
}

#[test]
fn the_program_ends_only_after_the_copy() {
    let place = Place::new();
    place.move_until_copying();
    let window = &place.bench.window;
    // Not yet: the copy is on its way.
    assert!(!window.invoke_close_asked());
    assert_eq!(place.bench.page(), Page::DatabaseSettings);
    place.bench.settle();
    assert!(window.invoke_close_asked());
    assert_eq!(place.files("new"), [""; 0]);
    assert_eq!(place.files("shelf"), ["Example.kdbx"]);
    place.assert_found_again(&place.from, &["Mail"]);
}

#[test]
fn a_lock_after_the_change_leaves_both_files() {
    let place = Place::new();
    let bench = &place.bench;
    place.move_until_noting();
    bench.run(Command::Lock);
    assert_eq!(bench.page(), Page::Unlock);
    assert_eq!(bench.question(), Question::None);
    assert_eq!(place.topics(), [Topic::FormerFileStays]);
    assert_eq!(place.files("shelf"), ["Example.kdbx"]);
    bench.unlock();
    bench.add_entry("Bank");
    place.assert_found_again(&place.to, &["Mail", "Bank"]);
}

#[test]
fn a_lock_and_settings_that_cannot_be_saved_lead_back() {
    let place = Place::new();
    let bench = &place.bench;
    let blocked = bench.block_folder("config");
    place.move_until_noting();
    bench.run(Command::Lock);
    assert!(place.topics().contains(&Topic::NotMoved));
    drop(blocked);
    bench.unlock();
    bench.run(Command::DatabaseSettings);
    place.assert_as_before();
}

#[test]
fn a_question_that_nobody_answers_leaves_the_former_file() {
    let place = Place::new();
    place.move_file();
    assert_eq!(place.bench.question(), Question::FormerFile);
    place.bench.pass(LONG);
    place.bench.settle();
    assert_eq!(place.bench.page(), Page::Unlock);
    assert_eq!(place.bench.question(), Question::None);
    assert_eq!(place.topics(), [Topic::FormerFileStays]);
    assert_eq!(place.files("shelf"), ["Example.kdbx"]);
}

#[test]
fn everything_is_saved_before_the_file_is_copied() {
    let place = Place::new();
    let bench = &place.bench;
    let preferences = bench.window.global::<Preferences>();
    preferences.invoke_set_save_automatically(false);
    bench.settle();
    bench.add_entry("Bank");
    assert_eq!(sample::titles_in(&place.from), ["Mail"]);
    // It cannot be saved: nothing is copied.
    let blocked = bench.block_folder("shelf");
    place.move_file();
    assert_eq!(place.page().get_place_problem(), "write-not-allowed");
    assert_eq!(place.files("new"), [""; 0]);
    drop(blocked);
    place.move_file();
    assert_eq!(bench.question(), Question::FormerFile);
    assert_eq!(sample::titles_in(&place.from), ["Mail", "Bank"]);
    assert_eq!(sample::titles_in(&place.to), ["Mail", "Bank"]);
}

#[test]
fn the_place_of_the_central_file_is_refused() {
    let (mut place, central) = Place::synced();
    fs::remove_file(&central).unwrap();
    place.to.clone_from(&central);
    place.move_file();
    assert_eq!(place.page().get_place_problem(), "is-sync-target");
    assert!(!central.exists());
    // The present place is no mistake, and nothing happens.
    place.to.clone_from(&place.from);
    place.move_file();
    assert_eq!(place.page().get_place_problem(), "");
    assert_eq!(place.bench.question(), Question::None);
    assert_eq!(place.files("shelf"), ["Example.kdbx"]);
}

#[test]
fn the_question_says_where_both_files_are() {
    let place = Place::new();
    place.move_file();
    let questions = place.bench.window.global::<Questions>();
    assert_eq!(Path::new(questions.get_path().as_str()), place.from);
    assert_eq!(Path::new(questions.get_link().as_str()), place.to);
    assert_eq!(questions.get_name(), "Family");
}
