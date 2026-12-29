//! What happens to the changes of the user.

use std::{
    cell::{Cell, RefCell},
    fs, io,
    sync::mpsc,
    thread,
};

use keemesh_core::{
    crypto::{Control, NoControl, Progress},
    kdbx::{Confirmed, Limits, LockedFile},
};
use keemesh_platform::testing::TestFolder;

use super::*;
use crate::{
    CreateJob, FileState, JobControl, NextStep, Occasion,
    config::Settings,
    next_step,
    storage::Step,
    testing::{
        PASSWORD, UNPROVEN, add, add_to, create, credentials, open, titles, titles_in, unlock,
    },
};

/// A folder with an open database.
fn example() -> (TestFolder, PathBuf, Session) {
    let folder = TestFolder::new();
    let path = folder.path().join("example.kdbx");
    let session = open(&path);
    (folder, path, session)
}

fn job(session: &Session) -> SaveJob {
    session.save_job().unwrap().expect("something to save")
}

fn save(session: &mut Session) -> SaveReport {
    let saved = job(session).run().unwrap();
    session.saved(saved)
}

#[test]
fn a_failed_change_changes_nothing() {
    let (_folder, _, mut session) = example();
    add(&mut session, "Mail");
    save(&mut session);
    let before = session.database().unwrap().clone();
    let result = session.change(|database, now| {
        add_to(database, "Half", now)?;
        database.root.entries.remove(0);
        Err::<(), _>(keemesh_core::Error::NoKey)
    });
    assert_eq!(result, Err(Error::Core(keemesh_core::Error::NoKey)));
    assert_eq!(*session.database().unwrap(), before);
    assert!(session.is_saved());
    assert!(session.save_job().unwrap().is_none());
}

#[test]
fn a_change_without_effect_needs_no_save() {
    let (_folder, _, mut session) = example();
    assert_eq!(session.change(|_, _| Ok(7)), Ok(7));
    assert!(session.is_saved());
}

#[test]
fn a_locked_database_has_nothing() {
    let (folder, path, mut session) = example();
    session.lock().unwrap();
    assert!(session.database().is_none() && session.remarks().is_none());
    assert!(session.look_job().is_none() && session.leftovers().is_empty());
    assert!(session.is_saved() && !session.is_read_only());
    assert_eq!(session.change(|_, _| Ok(())), Err(Error::Locked));
    assert_eq!(session.save_job().unwrap_err(), Error::Locked);
    let copy = folder.path().join("copy.kdbx");
    assert_eq!(session.copy_job(copy).unwrap_err(), Error::Locked);
    session.lock().unwrap();
    assert_eq!(session.path(), path);
}

#[test]
fn the_older_of_two_jobs_never_wins() {
    let (_folder, path, mut session) = example();
    add(&mut session, "First");
    let first = job(&session);
    add(&mut session, "Second");
    let second = job(&session);
    let second = second.run().unwrap();
    let written = fs::read(&path).unwrap();
    let first = first.run().unwrap();
    assert_eq!(fs::read(&path).unwrap(), written);
    assert_eq!(titles_in(&path), ["First", "Second"]);
    // The results come back in the wrong order as well.
    assert_eq!(session.saved(second), SaveReport::Done);
    assert!(session.is_saved());
    assert_eq!(session.saved(first), SaveReport::Done);
    assert!(session.is_saved());
}

#[test]
fn jobs_at_the_same_time_leave_the_newest_state() {
    let (folder, path, mut session) = example();
    let mut jobs = Vec::new();
    for number in 0..12 {
        add(&mut session, &format!("Entry {number}"));
        jobs.push(job(&session));
    }
    let results: Vec<Saved> = thread::scope(|scope| {
        let threads: Vec<_> = jobs
            .into_iter()
            .rev()
            .map(|job| scope.spawn(|| job.run().unwrap()))
            .collect();
        threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect()
    });
    for result in results {
        assert_eq!(session.saved(result), SaveReport::Done);
    }
    assert!(session.is_saved());
    assert_eq!(titles_in(&path).len(), 12);
    assert_eq!(folder.names(), ["example.kdbx"]);
}

#[test]
fn a_change_during_a_save_stays_unsaved() {
    let (_folder, path, mut session) = example();
    add(&mut session, "First");
    let running = job(&session);
    add(&mut session, "Second");
    let saved = running.run().unwrap();
    assert_eq!(session.saved(saved), SaveReport::Done);
    assert!(!session.is_saved());
    assert_eq!(session.lock(), Err(Error::NotSaved));
    assert_eq!(titles(session.database().unwrap()), ["First", "Second"]);
    save(&mut session);
    assert_eq!(titles_in(&path), ["First", "Second"]);
    session.lock().unwrap();
}

#[test]
fn an_error_at_any_step_keeps_the_changes() {
    let steps = Cell::new(0);
    for number in 0.. {
        let (folder, path, mut session) = example();
        add(&mut session, "Mail");
        steps.set(0);
        let fail = |_| {
            steps.set(steps.get() + 1);
            if steps.get() == number + 1 {
                return Err(io::ErrorKind::StorageFull.into());
            }
            Ok(())
        };
        let result = job(&session).run_with(&fail);
        if number == steps.get() {
            result.unwrap();
            break;
        }
        let error = result.unwrap_err();
        assert_eq!(error, Error::Write(io::ErrorKind::StorageFull));
        assert_eq!(error.code(), "write-full");
        assert!(!session.is_saved());
        assert_eq!(session.lock(), Err(Error::NotSaved));
        assert_eq!(folder.names(), ["example.kdbx"]);
        assert_eq!(save(&mut session), SaveReport::Done, "step {number}");
        assert_eq!(titles_in(&path), ["Mail"]);
    }
    assert!(steps.get() >= 8);
}

#[test]
fn two_programs_lose_nothing() {
    let (folder, path, mut session) = example();
    let mut other = open(&path);
    add(&mut other, "Foreign");
    assert_eq!(save(&mut other), SaveReport::Done);
    let look = |session: &Session| session.look_job().unwrap().run().unwrap();
    assert_eq!(look(&session), FileState::Changed);

    add(&mut session, "Own");
    let beside = folder.path().join("example (KeeMesh 1).kdbx");
    assert_eq!(save(&mut session), SaveReport::SavedBeside(beside.clone()));
    assert_eq!(titles_in(&path), ["Foreign"]);
    assert_eq!(titles_in(&beside), ["Own"]);
    // The session knows both, also when it is locked.
    assert_eq!(session.path(), beside);
    assert_eq!(session.original_path(), Some(&*path));
    assert_eq!(look(&session), FileState::Unchanged);

    // It goes on with its own file.
    add(&mut session, "More");
    assert_eq!(save(&mut session), SaveReport::Done);
    assert_eq!(titles_in(&beside), ["Own", "More"]);
    session.lock().unwrap();
    assert_eq!(session.original_path(), Some(&*path));
    assert!(session.unlocked(unlock(&session)));
    assert_eq!(titles(session.database().unwrap()), ["Own", "More"]);
    assert_eq!(folder.names().len(), 2);
}

/// The job that has found the change fails at its last step. The next one has
/// nothing to do any more, but the user has to know of the second file.
#[test]
fn a_second_file_is_reported_after_an_error() {
    let (folder, path, mut session) = example();
    let mut other = open(&path);
    add(&mut other, "Foreign");
    save(&mut other);
    add(&mut session, "Own");
    let fail = |step| match step {
        Step::FlushFolder => Err(io::Error::from(io::ErrorKind::Other)),
        _ => Ok(()),
    };
    job(&session).run_with(&fail).unwrap_err();
    let beside = folder.path().join("example (KeeMesh 1).kdbx");
    assert_eq!(save(&mut session), SaveReport::SavedBeside(beside.clone()));
    assert_eq!(session.path(), beside);
    assert_eq!(folder.names().len(), 2);
}

/// The result of an older job that comes late does not bring back an older
/// name.
#[test]
fn the_newest_job_names_the_file() {
    let (folder, path, mut session) = example();
    let change_by_other = |path: &Path| {
        let mut other = open(path);
        add(&mut other, "Foreign");
        save(&mut other);
    };
    change_by_other(&path);
    add(&mut session, "First");
    let first = job(&session).run().unwrap();
    add(&mut session, "Second");
    let one = folder.path().join("example (KeeMesh 1).kdbx");
    change_by_other(&one);
    let second = job(&session).run().unwrap();
    let two = folder.path().join("example (KeeMesh 2).kdbx");
    assert_eq!(session.saved(second), SaveReport::SavedBeside(two.clone()));
    session.saved(first);
    assert_eq!(session.path(), two);
    assert_eq!(titles_in(&two), ["First", "Second"]);
}

#[test]
fn a_deleted_file_is_reported() {
    let (_folder, path, mut session) = example();
    fs::remove_file(&path).unwrap();
    assert_eq!(
        session.look_job().unwrap().run().unwrap(),
        FileState::Missing
    );
    add(&mut session, "Mail");
    assert_eq!(save(&mut session), SaveReport::Recreated);
    assert_eq!(titles_in(&path), ["Mail"]);
}

#[test]
fn a_result_of_another_opening_says_nothing() {
    let (_folder, path, mut session) = example();
    let mut other = open(&path);
    add(&mut other, "Other");
    let result = job(&other).run().unwrap();
    add(&mut session, "Own");
    session.saved(result);
    assert!(!session.is_saved());
}

#[test]
fn an_open_database_with_changes_is_not_replaced() {
    let (_folder, _, mut session) = example();
    add(&mut session, "Mail");
    assert!(!session.unlocked(unlock(&session)));
    assert_eq!(titles(session.database().unwrap()), ["Mail"]);
    save(&mut session);
    assert!(session.unlocked(unlock(&session)));
    assert_eq!(titles(session.database().unwrap()), ["Mail"]);
}

#[test]
fn discarded_changes_are_gone() {
    let (_folder, path, mut session) = example();
    add(&mut session, "Kept");
    save(&mut session);
    add(&mut session, "Discarded");
    let waiting = job(&session);
    session.discard();
    assert!(session.database().is_none() && session.is_saved());
    // A job that has not even started does nothing.
    assert_eq!(waiting.run().unwrap_err(), Error::Discarded);
    assert_eq!(titles_in(&path), ["Kept"]);
    assert!(session.unlocked(unlock(&session)));
    add(&mut session, "Next");
    assert_eq!(save(&mut session), SaveReport::Done);
    assert_eq!(titles_in(&path), ["Kept", "Next"]);
}

/// The user discards at any moment of a save. Either the file is as before and
/// the job says so, or it has the change and the job says that.
#[test]
fn a_running_save_stops_when_its_changes_are_discarded() {
    let steps = [
        Step::Create,
        Step::Write,
        Step::Rights,
        Step::Flush,
        Step::ReadBack,
        Step::Compare,
        Step::Rename,
        Step::FlushFolder,
    ];
    for (number, step) in steps.into_iter().enumerate() {
        let (folder, path, mut session) = example();
        let before = fs::read(&path).unwrap();
        add(&mut session, "Mail");
        let job = job(&session);
        let session = RefCell::new(session);
        // The job has just looked whether it is still wanted.
        let watch = |current| {
            if current == step {
                session.borrow_mut().discard();
            }
            Ok(())
        };
        let result = job.run_with(&watch);
        // The step itself still happens; the next one does not, unless the file
        // has its name already.
        if number < steps.len() - 2 {
            assert_eq!(result.unwrap_err(), Error::Discarded, "{step:?}");
            assert_eq!(fs::read(&path).unwrap(), before, "{step:?}");
        } else {
            let mut session = session.into_inner();
            assert_eq!(session.saved(result.unwrap()), SaveReport::Done);
            assert!(session.database().is_none() && session.is_saved());
            assert_eq!(titles_in(&path), ["Mail"], "{step:?}");
        }
        assert_eq!(folder.names(), ["example.kdbx"], "{step:?}");
    }
}

/// The window must not stand still while the medium is slow.
#[test]
fn discarding_does_not_wait_for_a_running_save() {
    let (_folder, path, mut session) = example();
    add(&mut session, "Mail");
    let job = job(&session);
    let (is_running, running) = mpsc::channel();
    let (go_on, wait) = mpsc::channel::<()>();
    let writer = thread::spawn(move || {
        job.run_with(&|step| {
            if step == Step::Flush {
                is_running.send(()).unwrap();
                wait.recv().unwrap();
            }
            Ok(())
        })
    });
    running.recv().unwrap();
    session.discard();
    go_on.send(()).unwrap();
    assert_eq!(writer.join().unwrap().unwrap_err(), Error::Discarded);
    assert!(titles_in(&path).is_empty());
}

/// Nothing may hold the content or the key any longer: with the last holder
/// they are overwritten (SEC-03).
#[test]
fn locking_releases_the_key_and_the_content() {
    let (_folder, _, mut session) = example();
    for is_discarded in [false, true] {
        add(&mut session, "Mail");
        // The results of jobs are still on their way.
        let saved = job(&session).run().unwrap();
        let looked = session.look_job().unwrap();
        let content = &session.open.as_ref().unwrap().content;
        let database = Arc::downgrade(&content.database);
        let key = Arc::downgrade(&content.key);
        if is_discarded {
            session.discard();
        } else {
            session.saved(saved);
            session.lock().unwrap();
        }
        assert!(database.upgrade().is_none() && key.upgrade().is_none());
        looked.run().unwrap();
        assert!(session.unlocked(unlock(&session)));
    }
}

/// Closing a tab without a decision about the changes is no decision to lose
/// them.
#[test]
fn a_save_goes_on_when_the_session_is_released() {
    let (_folder, path, mut session) = example();
    add(&mut session, "Mail");
    let job = job(&session);
    drop(session);
    job.run().unwrap();
    assert_eq!(titles_in(&path), ["Mail"]);
}

#[test]
fn a_copy_changes_nothing_in_the_session() {
    let (folder, path, mut session) = example();
    add(&mut session, "Mail");
    let copy = folder.path().join("copy.kdbx");
    session.copy_job(copy.clone()).unwrap().run().unwrap();
    assert_eq!(titles_in(&copy), ["Mail"]);
    assert!(!session.is_saved());
    assert_eq!(session.path(), path);
    assert!(titles_in(&path).is_empty());
    // Neither an earlier copy nor the file that is open is replaced, whatever
    // the name for it is.
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut names = vec![copy, path.clone()];
    #[cfg(unix)]
    {
        let link = folder.path().join("link.kdbx");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        names.push(link);
    }
    for taken in names {
        let content = fs::read(&taken).unwrap();
        let error = session.copy_job(taken.clone()).unwrap().run().unwrap_err();
        assert_eq!(error, Error::Write(io::ErrorKind::AlreadyExists));
        assert_eq!(fs::read(&taken).unwrap(), content);
    }
}

fn app_paths(folder: &TestFolder) -> AppPaths {
    AppPaths {
        config: folder.path().join("config"),
        data: folder.path().join("home/data"),
        documents: None,
    }
}

#[test]
fn what_cannot_be_saved_is_rescued() {
    let (folder, path, mut session) = example();
    let paths = app_paths(&folder);
    add(&mut session, "First");
    let first = session.rescue_job(&paths).unwrap().run().unwrap();
    add(&mut session, "Second");
    // It does not have the last change.
    assert_eq!(session.lock_rescued(&first), Err(Error::NotSaved));
    assert_eq!(titles(session.database().unwrap()), ["First", "Second"]);
    let second = session.rescue_job(&paths).unwrap().run().unwrap();
    assert!(!session.is_saved());
    session.lock_rescued(&second).unwrap();
    assert!(session.database().is_none() && session.is_saved());
    session.lock_rescued(&second).unwrap();

    assert_eq!(first.path(), paths.data.join("example (KeeMesh 1).kdbx"));
    assert_eq!(second.path(), paths.data.join("example (KeeMesh 2).kdbx"));
    assert_eq!(titles_in(first.path()), ["First"]);
    assert_eq!(titles_in(second.path()), ["First", "Second"]);
    assert!(titles_in(&path).is_empty());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(second.path()), 0o600);
        assert_eq!(mode(&paths.data), 0o700);
    }
}

#[test]
fn a_rescue_for_another_session_does_not_count() {
    let (folder, path, mut session) = example();
    let mut other = open(&path);
    add(&mut session, "Own");
    add(&mut other, "Other");
    let rescued = other
        .rescue_job(&app_paths(&folder))
        .unwrap()
        .run()
        .unwrap();
    assert_eq!(session.lock_rescued(&rescued), Err(Error::NotSaved));
    assert!(session.database().is_some());
}

#[test]
fn a_failed_rescue_keeps_the_database_open() {
    let (folder, _, mut session) = example();
    let paths = app_paths(&folder);
    fs::write(folder.path().join("home"), "no folder").unwrap();
    add(&mut session, "Mail");
    let result = session.rescue_job(&paths).unwrap().run();
    assert!(matches!(result, Err(Error::Write(_))), "{result:?}");
    assert_eq!(session.lock(), Err(Error::NotSaved));
    assert_eq!(titles(session.database().unwrap()), ["Mail"]);
}

#[test]
fn a_file_without_proof_can_only_be_looked_at() {
    let folder = TestFolder::new();
    let path = folder.path().join("old.kdbx");
    fs::write(&path, UNPROVEN).unwrap();
    let mut session = open(&path);
    assert!(session.is_read_only());
    assert!(session.remarks().unwrap().file.header_hash_missing);
    let result = session.change(|database, now| add_to(database, "New", now));
    assert_eq!(result, Err(Error::ReadOnly));
    assert_eq!(titles(session.database().unwrap()), ["Mail"]);
    assert!(session.is_saved());
    session.lock().unwrap();
    assert!(!session.is_read_only());
    assert_eq!(fs::read(&path).unwrap(), UNPROVEN);
}

#[test]
fn a_new_database_never_replaces_a_file() {
    let folder = TestFolder::new();
    let path = folder.path().join("new.kdbx");
    let job = || CreateJob {
        path: path.clone(),
        name: "New".into(),
        credentials: credentials("one"),
    };
    // Known at once.
    fs::write(&path, "foreign").unwrap();
    let exists = Error::Write(io::ErrorKind::AlreadyExists);
    assert_eq!(job().run(&NoControl).unwrap_err(), exists);
    fs::remove_file(&path).unwrap();
    // It appears while the key is derived.
    let watch = |step| match step {
        Step::Rename => fs::write(&path, "foreign"),
        _ => Ok(()),
    };
    assert_eq!(job().run_with(&NoControl, &watch).unwrap_err(), exists);
    assert_eq!(fs::read(&path).unwrap(), b"foreign");
    assert_eq!(folder.names(), ["new.kdbx"]);
    let none = CreateJob {
        credentials: Credentials::default(),
        ..job()
    };
    let error = none.run(&NoControl).unwrap_err();
    assert_eq!(error, Error::Core(keemesh_core::Error::NoKey));
}

/// The first database of a user who has not chosen a folder.
#[test]
fn a_new_database_creates_only_the_data_folder() {
    let folder = TestFolder::new();
    let paths = app_paths(&folder);
    let job = |path: PathBuf| CreateJob {
        path,
        name: "New".into(),
        credentials: credentials("one"),
    };
    let missing = Error::Write(io::ErrorKind::NotFound);
    for path in [
        folder.path().join("missing/new.kdbx"),
        paths.data.join("missing/new.kdbx"),
    ] {
        let control = JobControl::default();
        let error = job(path.clone()).run_in(&paths, &control).unwrap_err();
        assert_eq!(error, missing, "{path:?}");
        // The user has not waited for the key.
        assert_eq!(control.last_progress(), None);
        assert!(folder.names().is_empty());
    }
    // Without the folders of the program, no folder is created at all.
    let path = paths.data.join("new.kdbx");
    assert_eq!(job(path.clone()).run(&NoControl).unwrap_err(), missing);
    assert!(folder.names().is_empty());

    let mut session = Session::new(path.clone());
    assert!(session.unlocked(job(path.clone()).run_in(&paths, &NoControl).unwrap()));
    add(&mut session, "Mail");
    assert_eq!(save(&mut session), SaveReport::Done);
    let exists = Error::Write(io::ErrorKind::AlreadyExists);
    assert_eq!(job(path).run_in(&paths, &NoControl).unwrap_err(), exists);
    let second = paths.data.join("second.kdbx");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = || fs::metadata(&paths.data).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(), 0o700);
        // A folder that exists stays as it is.
        fs::set_permissions(&paths.data, fs::Permissions::from_mode(0o750)).unwrap();
        job(second.clone()).run_in(&paths, &NoControl).unwrap();
        assert_eq!(mode(), 0o750);
        fs::remove_file(&second).unwrap();
    }
    fs::remove_dir_all(&paths.data).unwrap();
    fs::write(&paths.data, "no folder").unwrap();
    let error = job(second).run_in(&paths, &NoControl).unwrap_err();
    assert_eq!(error, Error::Write(io::ErrorKind::NotADirectory));
    assert_eq!(error.code(), missing.code());
    assert_eq!(fs::read(&paths.data).unwrap(), b"no folder");
}

#[test]
fn leftovers_are_reported_with_the_database() {
    let (folder, path, session) = example();
    assert!(session.leftovers().is_empty());
    let left = folder
        .path()
        .join(".example.kdbx.0123456789abcdef.keemesh.tmp");
    fs::copy(&path, &left).unwrap();
    let session = open(&path);
    assert_eq!(session.leftovers().len(), 1);
    assert_eq!(session.leftovers()[0].path, left);
    assert!(titles_in(&left).is_empty());
}

#[test]
fn wrong_keys_and_files_are_told_apart() {
    let (folder, path, mut session) = example();
    session.lock().unwrap();
    let wrong = session.unlock_job(credentials("wrong"), Confirmed::nothing());
    let error = wrong.run(&NoControl).unwrap_err();
    assert_eq!(error, Error::Core(keemesh_core::Error::WrongKey));
    let run = |path: PathBuf| {
        let job = Session::new(path).unlock_job(credentials("one"), Confirmed::nothing());
        job.run(&NoControl).unwrap_err()
    };
    let missing = run(folder.path().join("missing.kdbx"));
    assert_eq!(missing, Error::Read(io::ErrorKind::NotFound));
    assert_eq!(run(folder.path().to_owned()).code(), "read-no-file");
    fs::write(&path, "no database").unwrap();
    assert!(matches!(run(path), Error::Core(_)));
}

#[test]
fn the_cost_is_known_before_the_password() {
    let (_folder, _, session) = example();
    assert_eq!(session.cost_job().run(), Ok(Vec::new()));
}

/// Cancels when it is asked for the time with this number, counted from the
/// start of the key derivation. How often a job asks before that depends on how
/// long it waits for the derivations of other tests.
pub(super) struct CancelledAt {
    number: usize,
    asked: Cell<Option<usize>>,
}

impl CancelledAt {
    pub(super) fn new(number: usize) -> Self {
        Self {
            number,
            asked: Cell::new(None),
        }
    }

    pub(super) fn asked(&self) -> usize {
        self.asked.get().expect("a derivation that has started")
    }
}

impl Control for CancelledAt {
    fn is_cancelled(&self) -> bool {
        let Some(asked) = self.asked.get() else {
            return false;
        };
        self.asked.set(Some(asked + 1));
        asked >= self.number
    }

    fn progress(&self, _: Progress) {
        self.asked.set(Some(self.asked.get().unwrap_or(0)));
    }
}

/// At whatever moment the user cancels, the database stays locked. Most of the
/// moments lie behind the key derivation: a prepared file can take minutes to
/// unpack.
#[test]
fn unlocking_can_be_cancelled_until_the_end() {
    let folder = TestFolder::new();
    let path = folder.path().join("example.kdbx");
    create(&path);
    let session = Session::new(path.clone());
    let job = || session.unlock_job(credentials(PASSWORD), Confirmed::nothing());
    let cancelled = Error::Core(keemesh_core::Error::Cancelled);
    let before = JobControl::default();
    before.cancel();
    assert_eq!(job().run(&before).unwrap_err(), cancelled);

    // How often the derivation alone asks.
    let derivation = CancelledAt::new(usize::MAX);
    let data = fs::read(&path).unwrap();
    let file = LockedFile::read(&data, &Limits::DESKTOP).unwrap();
    let key = credentials(PASSWORD).into_key(false).unwrap();
    file.derive_key(&key, &Confirmed::nothing(), &derivation)
        .unwrap();

    let whole = CancelledAt::new(usize::MAX);
    job().run(&whole).unwrap();
    let whole = whole.asked();
    // More than the one question at the very end: it is asked while unpacking.
    assert!(whole > derivation.asked() + 1, "{whole}");
    for number in 0..whole {
        let error = job().run(&CancelledAt::new(number)).unwrap_err();
        assert_eq!(error, cancelled, "question {number} of {whole}");
        assert!(session.database().is_none());
    }
    job().run(&CancelledAt::new(whole)).unwrap();
}

/// The rule of [`next_step`] with a session instead of two values.
#[test]
fn the_next_step_follows_the_session() {
    let (_folder, _, mut session) = example();
    let mut settings = Settings::default();
    let step = |session: &Session, settings: &Settings| {
        [Occasion::Change, Occasion::Lock, Occasion::AutoLock]
            .map(|occasion| next_step(occasion, settings, session))
    };
    assert_eq!(step(&session, &settings), [NextStep::Nothing; 3]);
    add(&mut session, "Mail");
    assert_eq!(step(&session, &settings), [NextStep::Save; 3]);
    settings.save_automatically = false;
    let by_hand = [NextStep::Nothing, NextStep::Ask, NextStep::Save];
    assert_eq!(step(&session, &settings), by_hand);
    save(&mut session);
    assert_eq!(step(&session, &settings), [NextStep::Nothing; 3]);
}
