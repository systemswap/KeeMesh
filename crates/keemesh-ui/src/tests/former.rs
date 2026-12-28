//! The user is reminded of the file in which a database was before it moved, until
//! they have decided about it: also after the program has ended.

use std::{fs, path::Path, sync::Arc, time::Duration};

use keemesh_platform::testing::TestFolder;
use keemesh_service::config::ConfigStore;
use slint::{ComponentHandle, Model};

use super::{
    bench::{Bench, LONG, paths_in, start_again},
    central::state,
    moving::{Place, change_outside},
    sample,
    trouble::says_not_saved,
};
use crate::generated::{
    Command, DatabaseSettings, Dialog, Page, Question, Questions, Shell, StartPage, Topic,
};

/// Starts the program once more and opens the only database in the list.
fn open_again(folder: &Arc<TestFolder>, act: impl FnOnce(&Bench) + Send + 'static) {
    start_again(folder, move |bench| {
        let page = bench.window.global::<StartPage>();
        assert_eq!(page.get_databases().row_count(), 1);
        page.invoke_open(0);
        bench.settle();
        assert_eq!(bench.question(), Question::None);
        bench.unlock();
        act(bench);
    });
}

fn topics(bench: &Bench) -> Vec<Topic> {
    let notices = bench.window.global::<Shell>().get_notices();
    notices.iter().map(|notice| notice.topic).collect()
}

/// The next start asks nothing and says nothing.
fn assert_decided(folder: &Arc<TestFolder>) {
    open_again(folder, |bench| {
        assert_eq!(bench.question(), Question::None);
        assert_eq!(topics(bench), []);
    });
}

/// The file about which the user is asked.
fn asked_about(bench: &Bench) -> String {
    bench.window.global::<Questions>().get_path().into()
}

/// The time locks the database, also while there is a question.
fn lock_and_unlock(bench: &Bench) {
    bench.pass(LONG);
    bench.settle();
    assert_eq!(bench.page(), Page::Unlock);
    assert_eq!(bench.question(), Question::None);
    bench.unlock();
}

impl Place {
    fn folder_of_all(&self) -> &Arc<TestFolder> {
        &self.bench.folder
    }

    /// The folder of the former file becomes one that a sync program keeps in
    /// sync.
    fn share_former_folder(&self) {
        fs::create_dir(self.folder("shelf").join(".stfolder")).unwrap();
    }

    /// The user wants the former file as the central one, but it is not there at
    /// this moment. So nothing is decided.
    fn try_former_as_central(&self) {
        let away = self.folder("away.kdbx");
        self.share_former_folder();
        self.move_file();
        assert_eq!(self.bench.question(), Question::FormerFileAsCentral);
        fs::rename(&self.from, &away).unwrap();
        self.bench.press("Use as central file");
        assert_eq!(self.page().get_problem(), "read-not-found");
        fs::rename(&away, &self.from).unwrap();
        fs::remove_dir(self.folder("shelf").join(".stfolder")).unwrap();
    }
}

#[test]
fn a_question_without_an_answer_comes_again_at_the_next_start() {
    let place = Place::new();
    place.move_file();
    assert_eq!(place.bench.question(), Question::FormerFile);
    // The program ends here. Whatever the first one shows, it does nothing more.
    let (from, to) = (place.from.clone(), place.to.clone());
    open_again(place.folder_of_all(), move |bench| {
        assert_eq!(bench.question(), Question::FormerFile);
        assert_eq!(Path::new(&asked_about(bench)), from);
        let questions = bench.window.global::<Questions>();
        assert_eq!(Path::new(questions.get_link().as_str()), to);
        // This one has no trash.
        bench.press("Move to trash");
        bench.press("Delete for good");
        assert!(!from.exists());
        assert_eq!(sample::titles_in(&to), ["Mail"]);
        assert_eq!(topics(bench), []);
    });
    assert_decided(place.folder_of_all());
}

#[test]
fn an_end_right_after_the_settings_are_written_is_no_answer() {
    let place = Place::new();
    place.move_until_noting();
    // Nobody has looked at the former file yet.
    let paths = paths_in(place.folder_of_all().path());
    let start = std::time::Instant::now();
    while ConfigStore::open(&paths).1.databases[0].path != place.to {
        assert!(start.elapsed().as_secs() < 60);
        std::thread::sleep(Duration::from_millis(1));
    }
    open_again(place.folder_of_all(), |bench| {
        assert_eq!(bench.question(), Question::FormerFile);
    });
}

#[test]
fn a_question_that_a_lock_takes_away_comes_again() {
    let place = Place::new();
    let bench = &place.bench;
    place.move_file();
    assert_eq!(bench.question(), Question::FormerFile);
    lock_and_unlock(bench);
    assert_eq!(bench.question(), Question::FormerFile);
    assert_eq!(place.topics(), []);
    assert_eq!(place.files("shelf"), ["Example.kdbx"]);
    bench.press("Move to trash");
    assert_eq!(place.files("trash"), ["Example.kdbx"]);
    assert_decided(place.folder_of_all());
}

#[test]
fn the_question_without_a_trash_comes_again_from_the_start() {
    let place = Place::with_trash(false);
    let bench = &place.bench;
    place.move_file();
    bench.press("Move to trash");
    assert_eq!(bench.question(), Question::FormerFileForGood);
    lock_and_unlock(bench);
    assert_eq!(bench.question(), Question::FormerFile);
    assert_eq!(place.files("shelf"), ["Example.kdbx"]);
}

#[test]
fn keeping_the_file_is_an_answer() {
    let place = Place::new();
    place.move_file();
    place.bench.press("Keep it");
    lock_and_unlock(&place.bench);
    assert_eq!(place.bench.question(), Question::None);
    assert_decided(place.folder_of_all());
    assert_eq!(place.files("shelf"), ["Example.kdbx"]);
}

#[test]
fn a_file_that_cannot_be_deleted_is_told_once() {
    let place = Place::with_trash(false);
    let bench = &place.bench;
    place.move_file();
    bench.press("Move to trash");
    let blocked = bench.block_folder("shelf");
    bench.press("Delete for good");
    assert_eq!(bench.question(), Question::None);
    assert_eq!(place.topics(), [Topic::FormerFileStays]);
    drop(blocked);
    lock_and_unlock(bench);
    assert_eq!(bench.question(), Question::None);
    assert_decided(place.folder_of_all());
    assert_eq!(place.files("shelf"), ["Example.kdbx"]);
}

#[test]
fn a_file_that_is_gone_is_not_mentioned() {
    let place = Place::new();
    place.move_file();
    let content = fs::read(&place.from).unwrap();
    fs::remove_file(&place.from).unwrap();
    assert_decided(place.folder_of_all());
    // It is forgotten and not only hidden.
    fs::write(&place.from, content).unwrap();
    assert_decided(place.folder_of_all());
}

#[test]
fn a_file_with_another_content_is_told_once_and_never_offered() {
    let place = Place::new();
    place.move_file();
    change_outside(&place.from);
    open_again(place.folder_of_all(), |bench| {
        assert_eq!(bench.question(), Question::None);
        assert_eq!(topics(bench), [Topic::FormerFileChanged]);
    });
    assert_decided(place.folder_of_all());
    assert_eq!(sample::titles_in(&place.from), ["Mail", "From outside"]);
}

#[test]
fn whether_others_use_the_file_is_found_out_anew() {
    let place = Place::new();
    place.move_file();
    assert_eq!(place.bench.question(), Question::FormerFile);
    place.share_former_folder();
    let from = place.from.clone();
    open_again(place.folder_of_all(), move |bench| {
        assert_eq!(bench.page(), Page::Main);
        assert_eq!(bench.question(), Question::FormerFileAsCentral);
        bench.press("Use as central file");
        // The page says what has become of it.
        assert_eq!(bench.page(), Page::DatabaseSettings);
        assert_eq!(state(bench), "synced");
        let sync = bench.window.global::<DatabaseSettings>().get_sync();
        assert_eq!(Path::new(sync.path.as_str()), from);
    });
    assert_decided(place.folder_of_all());
}

#[test]
fn a_file_that_could_not_become_the_central_one_is_still_undecided() {
    let place = Place::new();
    place.try_former_as_central();
    // Not again and again: the page says why.
    place.bench.wait(3);
    assert_eq!(place.bench.question(), Question::None);
    open_again(place.folder_of_all(), |bench| {
        assert_eq!(bench.question(), Question::FormerFile);
    });
}

#[test]
fn the_question_waits_until_the_editor_is_closed() {
    let place = Place::new();
    let bench = &place.bench;
    bench.select("Mail");
    place.move_until_noting();
    bench.window.global::<Shell>().invoke_back();
    bench.run(Command::EditEntry);
    bench.wait(3);
    assert_eq!(bench.question(), Question::None);
    bench.enter("Title", "Letters");
    bench.press("Save");
    assert_eq!(bench.question(), Question::FormerFile);
}

#[test]
fn the_question_waits_until_a_dialog_is_closed() {
    let place = Place::new();
    let bench = &place.bench;
    place.move_until_noting();
    bench.run(Command::About);
    bench.wait(3);
    let shell = bench.window.global::<Shell>();
    assert_eq!(shell.get_dialog(), Dialog::About);
    assert_eq!(bench.question(), Question::None);
    bench.press_on_top("Close");
    assert_eq!(bench.question(), Question::FormerFile);
}

#[test]
fn the_question_waits_for_the_answer_to_another_one() {
    let (place, _) = Place::synced();
    let bench = &place.bench;
    place.move_until_noting();
    bench.press("Stop using it…");
    bench.wait(3);
    assert_eq!(bench.question(), Question::ForgetCentral);
    // The file is looked at only after that.
    place.share_former_folder();
    bench.press("Back");
    assert_eq!(bench.question(), Question::SharedFormerFile);
    // It is about the right file.
    assert_eq!(Path::new(&asked_about(bench)), place.from);
}

#[test]
fn the_question_waits_until_the_database_is_shown() {
    let place = Place::new();
    let bench = &place.bench;
    place.move_until_noting();
    bench.run(Command::StartPage);
    bench.wait(3);
    assert_eq!(bench.question(), Question::None);
    bench.select_tab("Family");
    assert_eq!(bench.question(), Question::FormerFile);
}

/// The user goes away while a job looks at the file.
#[test]
fn a_question_that_comes_too_late_waits_as_well() {
    let place = Place::new();
    let bench = &place.bench;
    place.move_until(|place| Path::new(&place.shown_path()) == place.to && !place.is_moving());
    bench.run(Command::StartPage);
    assert_eq!(bench.question(), Question::None);
    bench.select_tab("Family");
    assert_eq!(bench.question(), Question::FormerFile);
}

/// Its content is still in memory, because it could be saved nowhere.
#[test]
fn a_hidden_database_asks_again_when_it_is_shown() {
    let place = Place::new();
    let bench = &place.bench;
    bench.select("Mail");
    place.move_until_noting();
    bench.window.global::<Shell>().invoke_back();
    fs::create_dir_all(place.folder("data")).unwrap();
    let blocked = ["new", "data"].map(|name| bench.block_folder(name));
    bench.run(Command::DeleteEntry);
    assert_eq!(bench.question(), Question::FormerFile);
    lock_and_unlock(bench);
    // It was not opened again: the file does not have the change.
    assert!(!bench.has("Mail") && says_not_saved(bench));
    assert_eq!(sample::titles_in(&place.to), ["Mail"]);
    assert_eq!(bench.question(), Question::FormerFile);
    drop(blocked);
}

#[test]
fn a_database_that_moves_again_asks_about_every_former_file() {
    let mut place = Place::new();
    place.try_former_as_central();
    let first = place.from.clone();
    let third = place.folder("shared").join("Third.kdbx");
    let second = std::mem::replace(&mut place.to, third);
    place.move_file();
    let files = [first.clone(), second.clone()];
    open_again(place.folder_of_all(), move |bench| {
        for file in &files {
            assert_eq!(bench.question(), Question::FormerFile);
            assert_eq!(Path::new(&asked_about(bench)), file);
            bench.press("Keep it");
        }
        assert_eq!(bench.question(), Question::None);
    });
    assert_decided(place.folder_of_all());
    // The program that has moved it asks in the same way.
    for file in [&first, &second] {
        assert_eq!(Path::new(&asked_about(&place.bench)), file);
        place.bench.press("Move to trash");
        assert!(!file.exists());
    }
    assert_eq!(place.bench.question(), Question::None);
    assert_eq!(sample::titles_in(&place.to), ["Mail"]);
}

#[test]
fn a_database_that_moves_back_keeps_its_file() {
    let mut place = Place::new();
    place.try_former_as_central();
    let (old, new) = (place.from.clone(), place.to.clone());
    // The user puts the old file away, and then the database comes back.
    fs::remove_file(&old).unwrap();
    place.to.clone_from(&old);
    place.move_file();
    assert_eq!(place.bench.question(), Question::FormerFile);
    assert_eq!(Path::new(&asked_about(&place.bench)), new);
    place.bench.press("Move to trash");
    assert_eq!(place.bench.question(), Question::None);
    assert_eq!(sample::titles_in(&old), ["Mail"]);
    assert!(!new.exists());
    assert_decided(place.folder_of_all());
}
