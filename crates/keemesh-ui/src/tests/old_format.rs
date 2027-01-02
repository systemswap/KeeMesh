//! A local file of version 3.1 stays as it is until the user has agreed to another
//! format. Until then the database can only be looked at (KDBX-02).

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime},
};

use keemesh_core::{
    crypto::NoControl,
    kdbx::{Confirmed, Limits, LockedFile},
    model::Database,
    secret::SecretText,
};
use keemesh_platform::testing::TestFolder;
use keemesh_service::{Credentials, Session};
use slint::platform::Key;

use super::{
    bench::{Bench, Setup, TREE, for_each, open_to_look_at, start_again},
    fingers::{DESKTOP, PHONE},
    sample,
};
use crate::generated::{Command, Page, Question};

/// A file of version 3.1 with one entry, [`SHOP`].
pub(super) const OLD: &[u8] = include_bytes!("../../../../tests/corpus/files/kdbx31-password.kdbx");
const PASSWORD: &str = "Invented corpus passphrase ä€ 1";
pub(super) const SHOP: &str = "Example Shop";
/// The name of the database in it.
const NAME: &str = "Example Classic";

/// Part of the message why nothing can be changed.
pub(super) const ONLY_TO_READ: &str =
    "open for reading only, because the local file has the old format KDBX 3.1";

/// A file, and by what one can see that it was written.
pub(super) struct Untouched {
    pub(super) path: PathBuf,
    content: Vec<u8>,
    changed: SystemTime,
}

impl Untouched {
    /// Puts the file there, as another program would. It gets a time that no save could
    /// give it by chance.
    pub(super) fn put(path: &Path) -> Self {
        fs::write(path, OLD).unwrap();
        let long_ago = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(long_ago).unwrap();
        drop(file);
        Self {
            path: path.to_owned(),
            content: OLD.to_vec(),
            changed: fs::metadata(path).unwrap().modified().unwrap(),
        }
    }

    #[track_caller]
    pub(super) fn check(&self) {
        assert!(fs::read(&self.path).unwrap() == self.content, "other bytes");
        let changed = fs::metadata(&self.path).unwrap().modified().unwrap();
        assert_eq!(changed, self.changed);
        // Nothing lies beside it either.
        let folder = fs::read_dir(self.path.parent().unwrap()).unwrap();
        assert_eq!(folder.count(), 1);
    }
}

pub(super) fn version_of(path: &Path) -> u16 {
    let data = fs::read(path).unwrap();
    let file = LockedFile::read(&data, &Limits::DESKTOP).unwrap();
    file.header().version().major
}

fn open_outside(path: &Path) -> Session {
    let mut session = Session::new(path.to_owned());
    let credentials = Credentials {
        password: Some(SecretText::from(PASSWORD.to_owned())),
        key_file: None,
    };
    let job = session.unlock_job(credentials, Confirmed::nothing());
    session.unlocked(job.run(&NoControl).unwrap());
    session
}

/// The titles in the topmost group of a file with the password of [`OLD`].
pub(super) fn titles_in(path: &Path) -> Vec<String> {
    let session = open_outside(path);
    let mut titles = sample::titles(session.database().unwrap());
    titles.sort();
    titles
}

/// Converts a file, as another program would. `change` has to change something.
pub(super) fn convert_outside(path: &Path, change: impl FnOnce(&mut Database)) {
    let mut session = open_outside(path);
    session.allow_conversion();
    let changed = session.change(|database, _| {
        change(database);
        Ok(())
    });
    changed.unwrap();
    let saved = session.save_job().unwrap().unwrap().run().unwrap();
    session.saved(saved);
    assert_eq!(version_of(path), 4);
}

pub(super) fn unlock(bench: &Bench) {
    bench.type_password("Master password", PASSWORD);
    bench.press("Unlock");
}

/// The program with a database in a folder of its own, `shelf`. It is not open yet.
pub(super) fn on_shelf() -> (Arc<TestFolder>, PathBuf) {
    let folder = Arc::new(TestFolder::new());
    let shelf = folder.path().join("shelf");
    fs::create_dir(&shelf).unwrap();
    (folder, shelf.join("Old.kdbx"))
}

/// Opens the file at the start of the program, and unlocks it.
pub(super) fn open(folder: &Arc<TestFolder>, path: &Path) -> Bench {
    let bench = Bench::with(Arc::clone(folder), Setup::default());
    bench.desk.borrow_mut().open_at_start(path.to_owned());
    bench.settle();
    unlock(&bench);
    bench
}

fn open_old() -> (Bench, Untouched) {
    let (folder, path) = on_shelf();
    let untouched = Untouched::put(&path);
    (open(&folder, &path), untouched)
}

/// Whether something can be changed here. If not, the window says why.
#[track_caller]
pub(super) fn can_be_changed(bench: &Bench) -> bool {
    assert_eq!(bench.page(), Page::Main);
    // The bar of the compact layout has a shorter name for it.
    let can_add = bench.has("New entry") || bench.has("New");
    assert_ne!(can_add, bench.has_text(ONLY_TO_READ));
    can_add
}

/// The question comes up by itself, in both layouts. The keyboard starts at the answer
/// with which everything stays as it is.
#[test]
fn the_user_is_asked_right_after_the_unlocking() {
    for_each([DESKTOP, PHONE], |size| {
        let (bench, untouched) = open_old();
        bench.resize(size);
        assert_eq!(bench.question(), Question::ConvertDatabase);
        assert!(bench.has("Convert the local file to KDBX 4?"));
        let text = format!("The local KDBX file of “{NAME}” has the old format KDBX 3.1.");
        assert!(bench.has_text(&text));
        assert!(bench.hidden_parts().is_empty());
        bench.key(Key::Return);
        bench.settle();
        assert_eq!(bench.question(), Question::None);
        assert!(!can_be_changed(&bench));
        assert!(bench.has_text(ONLY_TO_READ));
        assert!(bench.rows(TREE).contains(&SHOP.to_owned()));
        bench.wait(60);
        assert_eq!(bench.question(), Question::None);
        untouched.check();
    });
}

/// Nothing is written at the answer. The next save makes it KDBX 4, with everything.
#[test]
fn a_yes_lets_the_next_save_convert_the_file() {
    for_each([DESKTOP, PHONE], |size| {
        let (bench, untouched) = open_old();
        bench.resize(size);
        bench.press("Convert");
        assert_eq!(bench.question(), Question::None);
        assert!(can_be_changed(&bench));
        bench.wait(60);
        untouched.check();
        bench.resize(DESKTOP);
        bench.add_entry("One");
        assert_eq!(version_of(&untouched.path), 4);
        assert_eq!(titles_in(&untouched.path), [SHOP, "One"]);
        assert_eq!(bench.question(), Question::None);
    });
}

/// Closing the question is no agreement.
#[test]
fn a_question_that_is_closed_is_a_no() {
    let (bench, untouched) = open_old();
    bench.key(Key::Escape);
    bench.settle();
    assert_eq!(bench.question(), Question::None);
    assert!(!can_be_changed(&bench));
    untouched.check();
}

#[test]
fn a_no_is_for_this_unlocking() {
    let (bench, untouched) = open_old();
    bench.press("Read only");
    bench.run(Command::Lock);
    assert_eq!(bench.page(), Page::Unlock);
    unlock(&bench);
    assert_eq!(bench.question(), Question::ConvertDatabase);
    bench.press("Read only");
    start_again(&bench.folder, |bench| {
        bench.press(NAME);
        unlock(bench);
        assert_eq!(bench.question(), Question::ConvertDatabase);
    });
    untouched.check();
}

/// Also when nothing was saved, so that the file still has the old format.
#[test]
fn a_yes_is_for_good() {
    let (bench, untouched) = open_old();
    bench.press("Convert");
    bench.run(Command::Lock);
    unlock(&bench);
    assert_eq!(bench.question(), Question::None);
    assert!(can_be_changed(&bench));
    start_again(&bench.folder, |bench| {
        bench.press(NAME);
        unlock(bench);
        assert_eq!(bench.question(), Question::None);
        assert!(can_be_changed(bench));
        bench.add_entry("One");
    });
    assert_eq!(version_of(&untouched.path), 4);
    assert_eq!(titles_in(&untouched.path), [SHOP, "One"]);
}

/// Who changes their mind finds the way on the page with the settings of the database.
#[test]
fn the_settings_of_the_database_offer_the_conversion() {
    for_each([DESKTOP, PHONE], |size| {
        let (bench, untouched) = open_old();
        bench.resize(size);
        bench.press("Read only");
        bench.press("Show…");
        assert_eq!(bench.page(), Page::DatabaseSettings);
        // The message does not lead to where one is.
        assert!(!bench.has("Show…"));
        bench.press("Convert…");
        assert_eq!(bench.question(), Question::ConvertDatabase);
        bench.press("Read only");
        assert_eq!(bench.question(), Question::None);
        untouched.check();
        bench.press("Convert…");
        bench.press_on_top("Convert");
        assert!(!bench.has("Convert…"));
        bench.press("Done");
        assert!(can_be_changed(&bench));
        untouched.check();
        bench.resize(DESKTOP);
        bench.add_entry("One");
        assert_eq!(titles_in(&untouched.path), [SHOP, "One"]);
        assert_eq!(version_of(&untouched.path), 4);
    });
}

/// The agreement is for one database and not for all.
#[test]
fn another_database_is_asked_about_as_well() {
    let (bench, _) = open_old();
    bench.press("Convert");
    let other = bench.folder.path().join("other");
    fs::create_dir(&other).unwrap();
    let other = Untouched::put(&other.join("Other.kdbx"));
    bench.desk.borrow_mut().open_at_start(other.path.clone());
    bench.settle();
    unlock(&bench);
    assert_eq!(bench.question(), Question::ConvertDatabase);
    bench.press("Read only");
    other.check();
}

/// Without a proof that the start of the file is unchanged, a save could make wrong
/// passwords permanent. No answer helps there, so nothing is asked.
#[test]
fn a_file_without_a_proven_header_is_not_asked_about() {
    let (bench, _) = open_to_look_at();
    assert_eq!(bench.question(), Question::None);
    assert!(bench.has_text("the start of the file is not protected against changes"));
    bench.run(Command::DatabaseSettings);
    assert!(!bench.has("Convert…"));
}

/// The databases of this program and every other one of KDBX 4 know nothing of this.
#[test]
fn a_database_of_the_new_format_is_not_asked_about() {
    let (folder, path) = on_shelf();
    fs::write(&path, OLD).unwrap();
    convert_outside(&path, |database| database.root.entries.clear());
    let bench = open(&folder, &path);
    assert_eq!(bench.question(), Question::None);
    assert!(can_be_changed(&bench));
    bench.run(Command::CloseTab);
    bench.create_database("Example");
    assert_eq!(bench.question(), Question::None);
    // If another program makes an older one of it, that is not what the user has chosen.
    let config = bench.folder.path().join("config/config.json");
    let config = fs::read_to_string(config).unwrap();
    assert_eq!(config.matches("\"allow_conversion\": true").count(), 1);
    bench.run(Command::DatabaseSettings);
    assert!(!bench.has("Convert…"));
}
