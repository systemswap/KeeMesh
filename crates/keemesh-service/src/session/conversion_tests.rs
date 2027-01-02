//! A file of version 3 stays as it is until the user has agreed (KDBX-02).

use std::{fs, time::SystemTime};

use keemesh_core::{
    crypto::NoControl,
    kdbx::{Confirmed, Limits, LockedFile},
    merge,
};
use keemesh_platform::testing::TestFolder;

use super::*;
use crate::{
    AfterFailure, NextStep, Occasion, after_failed_save,
    config::{Config, Settings},
    next_step,
    testing::{
        OLD_FORMAT, OLD_FORMAT_PASSWORD, UNPROVEN, add, add_to, adding, create, no_sign_ins, open,
        save_with_other_program, unlock_with,
    },
};

/// A file, and everything by which one can see that it was touched.
struct Untouched {
    path: PathBuf,
    content: Vec<u8>,
    changed: SystemTime,
    names: Vec<String>,
}

fn names_beside(path: &Path) -> Vec<String> {
    let entries = fs::read_dir(path.parent().unwrap()).unwrap();
    let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    let mut names: Vec<_> = names.collect();
    names.sort();
    names
}

impl Untouched {
    /// The file gets a time that no write could give it by chance.
    fn now(path: &Path) -> Self {
        let long_ago = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(long_ago).unwrap();
        drop(file);
        Self {
            path: path.to_owned(),
            content: fs::read(path).unwrap(),
            changed: fs::metadata(path).unwrap().modified().unwrap(),
            names: names_beside(path),
        }
    }

    fn check(&self) {
        assert!(fs::read(&self.path).unwrap() == self.content, "other bytes");
        let changed = fs::metadata(&self.path).unwrap().modified().unwrap();
        assert_eq!(changed, self.changed);
        assert_eq!(names_beside(&self.path), self.names);
    }
}

fn version_of(path: &Path) -> u16 {
    let data = fs::read(path).unwrap();
    let file = LockedFile::read(&data, &Limits::DESKTOP).unwrap();
    file.header().version().major
}

fn open_old(path: &Path) -> Session {
    let mut session = Session::new(path.to_owned());
    let unlocked = unlock_with(&session, OLD_FORMAT_PASSWORD);
    assert!(session.unlocked(unlocked));
    session
}

/// An open database, just opened from a file of version 3.
fn old() -> (TestFolder, PathBuf, Session) {
    let folder = TestFolder::new();
    let path = folder.path().join("old.kdbx");
    fs::write(&path, OLD_FORMAT).unwrap();
    let session = open_old(&path);
    (folder, path, session)
}

/// An open database with a file of version 4, in whose place another program has put
/// one of version 3 since. That one has an entry more. The one that it lacks is in
/// memory: the user has just entered it.
fn replaced() -> (TestFolder, PathBuf, Session, Untouched) {
    let folder = TestFolder::new();
    let path = folder.path().join("old.kdbx");
    fs::write(&path, OLD_FORMAT).unwrap();
    save_with_other_program(&path, OLD_FORMAT_PASSWORD, |database, _| {
        // As if it had never been there.
        database.root.entries.remove(0);
    });
    assert_eq!(version_of(&path), 4);
    let mut session = open_old(&path);
    assert_eq!((session.read_only(), session.conversion()), (None, None));
    add(&mut session, "Own");
    fs::write(&path, OLD_FORMAT).unwrap();
    let untouched = Untouched::now(&path);
    (folder, path, session, untouched)
}

fn take_in(session: &mut Session) -> Option<SaveReport> {
    let taken = session.take_in_job().unwrap().run().unwrap();
    taken.map(|taken| session.saved(taken))
}

fn save(session: &mut Session) -> Result<SaveReport> {
    let job = session.save_job().unwrap().expect("something to save");
    job.run().map(|saved| session.saved(saved))
}

fn save_all(session: &mut Session) {
    while !session.is_saved() {
        save(session).unwrap();
    }
}

fn titles_of(session: &Session) -> Vec<String> {
    let mut titles = crate::testing::titles(session.database().unwrap());
    titles.sort();
    titles
}

/// The titles of a database from the corpus, and some more.
fn titles_with(more: &[&str]) -> Vec<String> {
    let (_folder, _, session) = old();
    let mut titles = titles_of(&session);
    titles.extend(more.iter().map(|title| (*title).to_owned()));
    titles.sort();
    titles
}

fn paths_in(folder: &TestFolder) -> AppPaths {
    AppPaths {
        config: folder.path().join("home"),
        data: folder.path().join("home"),
        documents: None,
    }
}

#[test]
fn without_consent_nothing_reaches_the_file() {
    let (_folder, path, mut session) = old();
    let untouched = Untouched::now(&path);
    assert_eq!(session.read_only(), Some(ReadOnly::OldFormat));
    assert!(session.is_read_only());
    assert_eq!(session.conversion(), Some(Conversion::Open));
    let change = session.change(|database, now| add_to(database, "New", now));
    assert_eq!(change, Err(Error::ReadOnly));
    assert!(session.is_saved() && session.save_job().unwrap().is_none());
    assert_eq!(take_in(&mut session), None);
    let request = crate::sync::SyncRequest {
        targets: Vec::new(),
        rules: Arc::new(crate::sync::NoRules),
        sign_ins: no_sign_ins(),
        is_by_hand: true,
        confirmed: Confirmed::nothing(),
    };
    assert_eq!(session.sync_job(request).unwrap_err(), Error::OldFormat);
    untouched.check();
    session.refuse_conversion();
    assert_eq!(session.read_only(), Some(ReadOnly::OldFormat));
    assert_eq!(session.conversion(), Some(Conversion::Refused));
    for occasion in Occasion::ALL {
        let step = next_step(occasion, &Settings::default(), &session);
        assert_eq!(step, NextStep::Nothing);
    }
    session.lock().unwrap();
    assert_eq!((session.read_only(), session.conversion()), (None, None));
    untouched.check();
    // The answer was for this time.
    let unlocked = unlock_with(&session, OLD_FORMAT_PASSWORD);
    assert!(session.unlocked(unlocked));
    assert_eq!(session.conversion(), Some(Conversion::Open));
}

/// The consent alone writes nothing, and then the file has everything.
#[test]
fn with_consent_the_next_save_converts_the_file() {
    let (folder, path, mut session) = old();
    let untouched = Untouched::now(&path);
    session.refuse_conversion();
    session.allow_conversion();
    assert_eq!((session.read_only(), session.conversion()), (None, None));
    assert!(session.is_saved());
    untouched.check();

    let before = session.database().unwrap().clone();
    add(&mut session, "New");
    assert_eq!(save(&mut session), Ok(SaveReport::Done));
    assert_eq!(version_of(&path), 4);
    assert_eq!(folder.names(), ["old.kdbx"]);
    let reopened = open_old(&path);
    assert_eq!(reopened.conversion(), None);
    let after = reopened.database().unwrap();
    // Everything as it was, and the new entry. Only the name of the program is another.
    let mut written = session.database().unwrap().clone();
    written.meta.generator.clone_from(&after.meta.generator);
    assert_eq!(after, &written);
    let merged = merge::merge(after, &before).unwrap();
    assert!(merged.local.is_empty());
    let mut without = after.clone();
    assert_eq!(without.root.entries.pop().unwrap().current.title(), "New");
    without.root.times = before.root.times.clone();
    assert_eq!(without.root, before.root);
    assert_eq!(without.meta.custom_icons, before.meta.custom_icons);
    assert_eq!(without.deleted_objects, before.deleted_objects);
}

/// An older file comes back although the database was converted long ago, from a backup
/// for example. The user has agreed once.
#[test]
fn a_consent_from_before_counts_for_the_file_of_another_program() {
    let (_folder, path, mut session, _) = replaced();
    session.allow_conversion();
    let news = SaveReport::Merged { has_news: true };
    assert_eq!(take_in(&mut session), Some(news));
    assert_eq!((session.read_only(), session.conversion()), (None, None));
    assert_eq!(save(&mut session), Ok(SaveReport::Done));
    assert_eq!(version_of(&path), 4);
    assert_eq!(titles_of(&open_old(&path)), titles_with(&["Own"]));
}

#[test]
fn a_file_of_another_program_waits_for_the_answer() {
    let (_folder, path, mut session, untouched) = replaced();
    let news = SaveReport::Merged { has_news: true };
    assert_eq!(take_in(&mut session), Some(news));
    assert_eq!(titles_of(&session), titles_with(&["Own"]));
    assert_eq!(session.conversion(), Some(Conversion::Open));
    // Somebody is in the middle of a change. It is not refused.
    assert_eq!(session.read_only(), None);
    add(&mut session, "More");
    assert_eq!(save(&mut session), Err(Error::OldFormat));
    assert!(!session.is_saved());
    untouched.check();
    // Not even if the file is gone: nobody has agreed to another one in its place.
    let away = path.with_extension("away");
    fs::rename(&path, &away).unwrap();
    assert_eq!(save(&mut session), Err(Error::OldFormat));
    assert!(!path.exists());
    fs::rename(&away, &path).unwrap();
    untouched.check();

    // A save that was begun before the answer already follows it.
    let begun = session.save_job().unwrap().unwrap();
    session.allow_conversion();
    assert_eq!(session.conversion(), None);
    untouched.check();
    assert_eq!(session.saved(begun.run().unwrap()), SaveReport::Done);
    assert!(session.is_saved());
    assert_eq!(version_of(&path), 4);
    assert_eq!(titles_of(&open_old(&path)), titles_with(&["More", "Own"]));
}

/// A save finds the file, and not a look.
#[test]
fn a_save_that_finds_such_a_file_takes_it_in_and_ends() {
    let (_folder, _, mut session, untouched) = replaced();
    let news = SaveReport::Merged { has_news: true };
    assert_eq!(save(&mut session), Ok(news));
    assert_eq!(session.conversion(), Some(Conversion::Open));
    for _ in 0..2 * MERGES {
        assert_eq!(save(&mut session), Err(Error::OldFormat));
    }
    untouched.check();
}

/// What the user has entered is neither in the file nor lost.
#[test]
fn after_a_refusal_the_changes_go_into_a_rescued_copy() {
    let (folder, _, mut session, untouched) = replaced();
    take_in(&mut session);
    session.refuse_conversion();
    assert_eq!(session.read_only(), Some(ReadOnly::OldFormat));
    let change = session.change(|database, now| add_to(database, "New", now));
    assert_eq!(change, Err(Error::ReadOnly));
    assert!(!session.is_settled());
    assert_eq!(session.lock(), Err(Error::NotSaved));
    assert_eq!(session.removal_job().unwrap_err(), Error::NotSaved);
    let settings = Settings::default();
    let step = |session: &Session| next_step(Occasion::AutoLock, &settings, session);
    assert_eq!(step(&session), NextStep::Save);

    let paths = paths_in(&folder);
    let rescued = session.rescue_job(&paths).unwrap().run().unwrap();
    assert!(session.note_rescued(&rescued));
    assert!(session.is_settled() && !session.is_saved());
    assert_eq!(step(&session), NextStep::Nothing);
    assert_eq!(titles_of(&open_old(rescued.path())), titles_with(&["Own"]));
    // A save that was begun before does not bring them into the file either.
    assert_eq!(save(&mut session), Err(Error::OldFormat));
    session.lock().unwrap();
    assert_eq!(session.state(), SessionState::Locked);
    assert!(fs::read(&untouched.path).unwrap() == untouched.content);
    assert_eq!(titles_of(&open_old(&untouched.path)), titles_with(&[]));
}

/// The user changes their mind: then the changes belong into the file and not only into
/// the copy.
#[test]
fn a_consent_after_the_refusal_saves_what_was_rescued() {
    let (folder, path, mut session, _) = replaced();
    take_in(&mut session);
    session.refuse_conversion();
    let paths = paths_in(&folder);
    let rescued = session.rescue_job(&paths).unwrap().run().unwrap();
    assert!(session.note_rescued(&rescued));
    session.allow_conversion();
    assert!(!session.is_settled());
    assert_eq!(session.lock(), Err(Error::NotSaved));
    save_all(&mut session);
    session.lock().unwrap();
    assert_eq!(titles_of(&open_old(&path)), titles_with(&["Own"]));
}

/// A copy counts for what is in it and for nothing else.
#[test]
fn a_rescued_copy_counts_only_for_its_own_state() {
    let (folder, _, mut session, _) = replaced();
    let paths = paths_in(&folder);
    let early = session.rescue_job(&paths).unwrap().run().unwrap();
    take_in(&mut session);
    assert!(!session.note_rescued(&early));
    assert!(!session.is_settled());
    let rescued = session.rescue_job(&paths).unwrap().run().unwrap();
    assert!(session.note_rescued(&rescued));
    // As long as the user has not answered, they can go on.
    add(&mut session, "More");
    assert!(!session.is_settled());
    // And where the file can be written, a copy is no reason not to do so.
    let (_folder, _, mut other) = {
        let folder = TestFolder::new();
        let path = folder.path().join("new.kdbx");
        create(&path);
        let session = open(&path);
        (folder, path, session)
    };
    add(&mut other, "Mail");
    assert!(!other.note_rescued(&rescued));
    let rescued = other.rescue_job(&paths).unwrap().run().unwrap();
    assert!(other.note_rescued(&rescued) && !other.is_settled());
}

/// The one who has agreed to nothing and has changed nothing either loses nothing.
#[test]
fn a_refusal_without_changes_leaves_nothing_behind() {
    let folder = TestFolder::new();
    let path = folder.path().join("old.kdbx");
    fs::write(&path, OLD_FORMAT).unwrap();
    save_with_other_program(&path, OLD_FORMAT_PASSWORD, |_, _| {});
    let mut session = open_old(&path);
    fs::write(&path, OLD_FORMAT).unwrap();
    let untouched = Untouched::now(&path);
    take_in(&mut session);
    assert_eq!(session.conversion(), Some(Conversion::Open));
    session.refuse_conversion();
    assert!(session.is_saved());
    session.lock().unwrap();
    untouched.check();
}

/// Nobody is there to answer.
#[test]
fn a_hidden_database_is_rescued_and_locked() {
    let (folder, _, mut session, untouched) = replaced();
    session.hide();
    assert_eq!(
        save(&mut session),
        Ok(SaveReport::Merged { has_news: true })
    );
    assert_eq!(save(&mut session), Err(Error::OldFormat));
    assert_eq!(after_failed_save(Occasion::AutoLock), AfterFailure::Rescue);
    let paths = paths_in(&folder);
    let rescued = session.rescue_job(&paths).unwrap().run().unwrap();
    session.lock_rescued(&rescued).unwrap();
    assert_eq!(session.state(), SessionState::Locked);
    assert_eq!(titles_of(&open_old(rescued.path())), titles_with(&["Own"]));
    assert!(fs::read(&untouched.path).unwrap() == untouched.content);
}

/// Another program works with the file while it can only be looked at here.
#[test]
fn a_database_that_can_only_be_looked_at_follows_its_file() {
    let (_folder, path, mut session) = old();
    session.refuse_conversion();
    save_with_other_program(&path, OLD_FORMAT_PASSWORD, adding("Foreign"));
    let untouched = Untouched::now(&path);
    let news = SaveReport::Merged { has_news: true };
    assert_eq!(take_in(&mut session), Some(news));
    assert_eq!(titles_of(&session), titles_with(&["Foreign"]));
    untouched.check();
    // It has become one of version 4 there.
    assert_eq!((session.read_only(), session.conversion()), (None, None));
    add(&mut session, "Own");
    assert_eq!(save(&mut session), Ok(SaveReport::Done));
    // And back. What was entered since then needs an answer of its own.
    add(&mut session, "More");
    fs::write(&path, OLD_FORMAT).unwrap();
    take_in(&mut session);
    assert_eq!(session.read_only(), None);
    assert_eq!(session.conversion(), Some(Conversion::Open));
}

/// The file is copied and not written anew.
#[test]
fn a_file_of_version_3_moves_as_it_is() {
    let (folder, path, mut session) = old();
    let to = folder.path().join("new.kdbx");
    let move_it = |session: &mut Session| {
        let job = session.relocate_job(to.clone(), &Config::default());
        let done = job.unwrap().unwrap().run_in(&paths_in(&folder)).unwrap();
        session.relocated(done).unwrap()
    };
    let former = move_it(&mut session);
    assert!(fs::read(&to).unwrap() == OLD_FORMAT && fs::read(&path).unwrap() == OLD_FORMAT);
    assert_eq!(session.conversion(), Some(Conversion::Open));
    session.allow_conversion();
    assert!(session.back_to(&former));
    assert_eq!(session.conversion(), None);
    fs::remove_file(&to).unwrap();
    move_it(&mut session);
    assert_eq!(session.conversion(), None);
    add(&mut session, "New");
    save_all(&mut session);
    assert_eq!((version_of(&to), version_of(&path)), (4, 3));
}

/// There is nothing to agree to: its passwords may be wrong.
#[test]
fn a_file_without_a_proven_header_cannot_be_converted() {
    let folder = TestFolder::new();
    let path = folder.path().join("old.kdbx");
    fs::write(&path, UNPROVEN).unwrap();
    let mut session = open(&path);
    for _ in 0..2 {
        assert_eq!(session.read_only(), Some(ReadOnly::UnprovenHeader));
        assert_eq!(session.conversion(), None);
        session.allow_conversion();
    }
    let change = session.change(|database, now| add_to(database, "New", now));
    assert_eq!(change, Err(Error::ReadOnly));

    // Nothing of such a file comes into an open database, and it is not replaced either.
    let path = folder.path().join("new.kdbx");
    let mut session = open(&path);
    add(&mut session, "Own");
    fs::write(&path, UNPROVEN).unwrap();
    let taken = session.take_in_job().unwrap().run();
    assert_eq!(taken.unwrap_err(), Error::Changed);
    assert_eq!(session.conversion(), None);
    let report = save(&mut session).unwrap();
    assert!(matches!(report, SaveReport::SavedBeside(_)), "{report:?}");
    assert_eq!(fs::read(&path).unwrap(), UNPROVEN);
}

/// What this program has written itself never leads to a question.
#[test]
fn a_new_database_knows_nothing_of_all_this() {
    let folder = TestFolder::new();
    let path = folder.path().join("new.kdbx");
    let job = crate::CreateJob {
        path: path.clone(),
        name: "New".into(),
        credentials: crate::testing::credentials("one"),
    };
    let mut session = Session::new(path);
    assert!(session.unlocked(job.run(&NoControl).unwrap()));
    assert_eq!((session.read_only(), session.conversion()), (None, None));
    add(&mut session, "First");
    assert_eq!(save(&mut session), Ok(SaveReport::Done));
    assert_eq!((session.read_only(), session.conversion()), (None, None));
}
