//! A database that is hidden because its changes cannot be saved.

use std::{fs, io, sync::Mutex, thread};

use keemesh_core::{
    crypto::{AesKdf, Control, KdfParams, NoControl, Progress},
    edit,
    kdbx::{Confirmed, Settings as FileSettings},
    secret::SecretBytes,
};
use keemesh_platform::testing::TestFolder;

use super::{tests::CancelledAt, *};
use crate::{
    AfterFailure, JobControl, NextStep, Occasion, SaveReport, after_failed_save,
    config::Settings,
    next_step,
    storage::{create_new, no_watch},
    testing::{PASSWORD, add, credentials, open, titles, titles_in},
};

/// The changes of the example that the file does not have.
const CHANGES: [&str; 2] = ["Invented One", "Invented Two"];

/// A database with two changes that cannot be saved: its folder is gone.
struct Example {
    folder: TestFolder,
    path: PathBuf,
    session: Session,
}

impl Example {
    fn new() -> Self {
        let folder = TestFolder::new();
        fs::create_dir(folder.path().join("drive")).unwrap();
        let path = folder.path().join("drive/example.kdbx");
        let mut session = open(&path);
        for title in CHANGES {
            add(&mut session, title);
        }
        Self {
            folder,
            path,
            session,
        }
    }

    /// The same, hidden after a save has failed.
    fn hidden() -> Self {
        let mut example = Self::new();
        example.take_away();
        let job = example.session.save_job().unwrap().unwrap();
        assert_eq!(
            job.run().unwrap_err(),
            Error::Write(io::ErrorKind::NotFound)
        );
        example.session.hide();
        assert_eq!(example.session.state(), SessionState::Hidden);
        example
    }

    fn take_away(&self) {
        let drive = self.folder.path().join("drive");
        fs::rename(drive, self.folder.path().join("away")).unwrap();
    }

    fn give_back(&self) {
        let drive = self.folder.path().join("drive");
        fs::rename(self.folder.path().join("away"), drive).unwrap();
    }

    fn reveal(&self, credentials: Credentials) -> Result<Revealed> {
        let job = self.session.reveal_job(credentials);
        job.expect("a hidden database").run(&NoControl)
    }

    /// Whatever happens, the changes are still there.
    fn assert_hidden(&self) {
        let session = &self.session;
        assert_eq!(session.state(), SessionState::Hidden);
        assert!(!session.is_saved());
        let content = &session.open.as_ref().unwrap().content;
        assert_eq!(titles(&content.database), CHANGES);
    }

    fn assert_open(&self) {
        assert_eq!(self.session.state(), SessionState::Open);
        assert_eq!(titles(self.session.database().unwrap()), CHANGES);
    }
}

fn wrong_key() -> Error {
    Error::Core(keemesh_core::Error::WrongKey)
}

#[test]
fn a_hidden_database_shows_nothing() {
    let mut example = Example::hidden();
    let session = &mut example.session;
    assert!(session.database().is_none() && session.remarks().is_none());
    assert!(session.look_job().is_none() && session.leftovers().is_empty());
    assert!(!session.is_read_only());
    assert_eq!(session.change(|_, _| Ok(())), Err(Error::Locked));
    let peek = |database: &mut Database, _| Ok(titles(database));
    assert_eq!(session.change(peek), Err(Error::Locked));
    assert_eq!(session.lock(), Err(Error::NotSaved));
    assert_eq!(session.path(), example.path);

    // Nor does anything that can be asked for.
    let session = &example.session;
    let paths = AppPaths {
        config: example.folder.path().into(),
        data: example.folder.path().into(),
        documents: None,
    };
    let texts = [
        format!("{session:?}"),
        format!("{:?}", session.save_job()),
        format!("{:?}", session.rescue_job(&paths)),
        format!("{:?}", session.copy_job("copy.kdbx".into())),
        format!("{:?}", session.reveal_job(credentials(PASSWORD))),
        format!("{:?}", example.reveal(credentials(PASSWORD))),
    ];
    for text in texts {
        let secrets = ["Invented", "Example", PASSWORD];
        assert!(
            !secrets.iter().any(|secret| text.contains(secret)),
            "{text}"
        );
    }
    example.assert_hidden();
}

/// The file is gone all the time.
#[test]
fn only_the_right_credentials_show_it_with_every_change() {
    let mut example = Example::hidden();
    let with_key_file = |password: Option<&str>| Credentials {
        password: password.map(|text| text.to_owned().into()),
        key_file: Some(SecretBytes::from(b"invented key".to_vec())),
    };
    for wrong in [
        credentials("one two"),
        credentials("One two three"),
        credentials(""),
        with_key_file(Some(PASSWORD)),
        with_key_file(None),
    ] {
        assert_eq!(example.reveal(wrong).unwrap_err(), wrong_key());
        example.assert_hidden();
    }
    let nothing = example.reveal(Credentials::default());
    assert_eq!(
        nothing.unwrap_err(),
        Error::Core(keemesh_core::Error::NoKey)
    );
    example.assert_hidden();

    let revealed = example.reveal(credentials(PASSWORD)).unwrap();
    // The proof alone changes nothing.
    example.assert_hidden();
    assert!(example.session.revealed(revealed));
    example.assert_open();
    assert!(!example.session.is_saved());

    // Everything goes on as before.
    add(&mut example.session, "Third");
    example.give_back();
    let saved = example.session.save_job().unwrap().unwrap().run().unwrap();
    assert_eq!(example.session.saved(saved), SaveReport::Done);
    assert_eq!(example.session.state(), SessionState::Open);
    example.session.lock().unwrap();
    assert_eq!(titles_in(&example.path), [CHANGES[0], CHANGES[1], "Third"]);
}

/// Keeps the rounds that a derivation has reported.
#[derive(Default)]
struct Rounds(Mutex<Option<u64>>);

impl Control for Rounds {
    fn is_cancelled(&self) -> bool {
        false
    }

    fn progress(&self, progress: Progress) {
        if let Progress::Rounds { total, .. } = progress {
            *self.0.lock().unwrap() = Some(total);
        }
    }
}

/// Otherwise passwords could be tried faster than with the file.
#[test]
fn the_check_costs_as_much_as_unlocking() {
    const ROUNDS: u64 = 123_456;
    let folder = TestFolder::new();
    let path = folder.path().join("example.kdbx");
    let database = edit::new_database("Example", "Example", Time::now()).unwrap();
    let mut settings = FileSettings::for_new_database().unwrap();
    settings.kdf = KdfParams::Aes(AesKdf {
        salt: [0; 32],
        rounds: ROUNDS,
    });
    let key = credentials(PASSWORD).into_key(true).unwrap();
    let content = Content {
        key: Arc::new(settings.renew_key(&key, &NoControl).unwrap()),
        database: Arc::new(database),
        settings: Arc::new(settings),
        master_key: Arc::new(key),
    };
    create_new(&path, &content.to_file().unwrap(), &no_watch).unwrap();

    let mut session = Session::new(path);
    let unlocking = Rounds::default();
    let job = session.unlock_job(credentials(PASSWORD), Confirmed::nothing());
    assert!(session.unlocked(job.run(&unlocking).unwrap()));
    add(&mut session, "Mail");
    session.hide();
    for password in ["wrong", PASSWORD] {
        let revealing = Rounds::default();
        let job = session.reveal_job(credentials(password)).unwrap();
        assert_eq!(job.run(&revealing).is_ok(), password == PASSWORD);
        assert_eq!(*revealing.0.lock().unwrap(), Some(ROUNDS));
    }
    assert_eq!(*unlocking.0.lock().unwrap(), Some(ROUNDS));
}

#[test]
fn a_save_that_succeeds_later_locks() {
    let mut example = Example::hidden();
    let retry = |example: &Example| example.session.save_job().unwrap().unwrap().run();
    assert!(retry(&example).is_err());
    example.assert_hidden();
    // The user is just giving the credentials when the drive comes back.
    let revealed = example.reveal(credentials(PASSWORD)).unwrap();
    example.give_back();
    let saved = retry(&example).unwrap();
    let database = Arc::downgrade(&example.session.open.as_ref().unwrap().content.database);
    assert_eq!(example.session.saved(saved), SaveReport::Done);
    assert_eq!(example.session.state(), SessionState::Locked);
    assert!(example.session.is_saved() && database.upgrade().is_none());
    assert!(!example.session.revealed(revealed));
    assert_eq!(example.session.state(), SessionState::Locked);
    assert_eq!(titles_in(&example.path), CHANGES);
}

/// A job that was started before the last change is not enough.
#[test]
fn an_older_save_does_not_lock() {
    let mut example = Example::new();
    let older = example.session.save_job().unwrap().unwrap();
    add(&mut example.session, "Third");
    example.session.hide();
    example.session.saved(older.run().unwrap());
    assert_eq!(example.session.state(), SessionState::Hidden);
    assert!(!example.session.is_saved());
    let newest = example.session.save_job().unwrap().unwrap();
    example.session.saved(newest.run().unwrap());
    assert_eq!(example.session.state(), SessionState::Locked);
    assert_eq!(titles_in(&example.path).len(), 3);
}

#[test]
fn a_rescue_that_succeeds_later_locks() {
    let mut example = Example::hidden();
    let data = example.folder.path().join("data");
    fs::write(&data, "no folder").unwrap();
    let paths = AppPaths {
        config: example.folder.path().join("config"),
        data: data.clone(),
        documents: None,
    };
    let rescue = |example: &Example| example.session.rescue_job(&paths).unwrap().run();
    assert!(rescue(&example).is_err());
    example.assert_hidden();
    fs::remove_file(&data).unwrap();
    let rescued = rescue(&example).unwrap();
    example.assert_hidden();
    example.session.lock_rescued(&rescued).unwrap();
    assert_eq!(example.session.state(), SessionState::Locked);
    assert_eq!(titles_in(rescued.path()), CHANGES);
}

/// The medium of the database is full or gone, and the user has another one at
/// hand.
#[test]
fn a_hidden_database_can_be_copied_elsewhere() {
    let example = Example::hidden();
    let copy = example.folder.path().join("copy.kdbx");
    let job = |path: &Path| example.session.copy_job(path.to_owned()).unwrap();
    job(&copy).run().unwrap();
    // The copy is no save: the database waits for its own file.
    example.assert_hidden();
    assert!(example.session.save_job().unwrap().is_some());
    assert_eq!(example.session.path(), example.path);

    let mut other = Session::new(copy.clone());
    let wrong = other.unlock_job(credentials("wrong"), Confirmed::nothing());
    assert_eq!(wrong.run(&NoControl).unwrap_err(), wrong_key());
    let right = other.unlock_job(credentials(PASSWORD), Confirmed::nothing());
    assert!(other.unlocked(right.run(&NoControl).unwrap()));
    assert_eq!(titles(other.database().unwrap()), CHANGES);

    // It replaces nothing, and a copy that fails changes nothing either.
    let before = fs::read(&copy).unwrap();
    let exists = Error::Write(io::ErrorKind::AlreadyExists);
    assert_eq!(job(&copy).run().unwrap_err(), exists);
    assert_eq!(fs::read(&copy).unwrap(), before);
    let missing = Error::Write(io::ErrorKind::NotFound);
    assert_eq!(job(&example.path).run().unwrap_err(), missing);
    example.assert_hidden();
}

#[test]
fn hidden_changes_can_be_discarded() {
    let mut example = Example::hidden();
    let revealed = example.reveal(credentials(PASSWORD)).unwrap();
    let job = example.session.save_job().unwrap().unwrap();
    example.give_back();
    example.session.discard();
    assert_eq!(example.session.state(), SessionState::Locked);
    assert!(example.session.is_saved());
    assert_eq!(job.run().unwrap_err(), Error::Discarded);
    // The proof does not bring them back.
    assert!(!example.session.revealed(revealed));
    assert!(example.session.database().is_none());
    assert!(titles_in(&example.path).is_empty());
}

/// Somebody has given the credentials, and then the screen was locked.
#[test]
fn a_proof_is_good_for_one_time_only() {
    let mut example = Example::hidden();
    let earlier = example.reveal(credentials(PASSWORD)).unwrap();
    example.session.hide();
    assert!(!example.session.revealed(earlier));
    example.assert_hidden();

    let first = example.reveal(credentials(PASSWORD)).unwrap();
    let second = example.reveal(credentials(PASSWORD)).unwrap();
    assert!(example.session.revealed(first));
    example.session.hide();
    assert!(!example.session.revealed(second));
    example.assert_hidden();

    // Another database with the same password is not this one.
    let other = Example::hidden();
    let foreign = other.reveal(credentials(PASSWORD)).unwrap();
    example.session.hidings = other.session.hidings;
    assert!(!example.session.revealed(foreign));
    example.assert_hidden();
}

/// The unlock page is the same one, so the user interface could take the
/// wrong way.
#[test]
fn opening_the_file_does_not_replace_hidden_changes() {
    let mut example = Example::hidden();
    example.give_back();
    let session = &example.session;
    let job = session.unlock_job(credentials(PASSWORD), Confirmed::nothing());
    let opened = job.run(&NoControl).unwrap();
    assert!(!example.session.unlocked(opened));
    example.assert_hidden();
}

#[test]
fn what_is_saved_is_locked_and_not_hidden() {
    let mut example = Example::new();
    let saved = example.session.save_job().unwrap().unwrap().run().unwrap();
    // The save has ended, but the session does not know it yet.
    example.session.hide();
    example.assert_hidden();
    example.session.saved(saved);
    assert_eq!(example.session.state(), SessionState::Locked);
    assert!(example.session.reveal_job(credentials(PASSWORD)).is_none());
    example.session.hide();
    assert_eq!(example.session.state(), SessionState::Locked);

    let mut session = open(&example.path);
    assert_eq!(session.state(), SessionState::Open);
    assert!(session.reveal_job(credentials(PASSWORD)).is_none());
    session.hide();
    assert_eq!(session.state(), SessionState::Locked);
}

/// The rule for what comes next is the one for an open database.
#[test]
fn hidden_changes_are_still_to_be_saved() {
    let example = Example::hidden();
    let mut settings = Settings::default();
    let step = |settings: &Settings, occasion| next_step(occasion, settings, &example.session);
    for occasion in [Occasion::AutoLock, Occasion::ScreenLock, Occasion::Quit] {
        assert_eq!(step(&settings, occasion), NextStep::Save);
    }
    settings.save_automatically = false;
    assert_eq!(step(&settings, Occasion::AutoLock), NextStep::Save);
    assert_eq!(step(&settings, Occasion::Quit), NextStep::Ask);
}

/// Before, during and after the derivation, the changes stay hidden.
#[test]
fn revealing_can_be_cancelled() {
    let example = Example::hidden();
    let job = || example.session.reveal_job(credentials(PASSWORD)).unwrap();
    let cancelled = Error::Core(keemesh_core::Error::Cancelled);
    let before = JobControl::default();
    before.cancel();
    assert_eq!(job().run(&before).unwrap_err(), cancelled);
    let whole = CancelledAt::new(usize::MAX);
    job().run(&whole).unwrap();
    for number in 0..whole.asked() {
        let error = job().run(&CancelledAt::new(number)).unwrap_err();
        assert_eq!(error, cancelled, "question {number}");
        example.assert_hidden();
    }
}

/// Whatever the user gives and however the save ends meanwhile, and whichever
/// result comes first: only the right credentials show the changes, and they
/// are in the file or still in memory.
#[test]
fn a_check_during_a_save_loses_nothing() {
    use SessionState::{Hidden, Locked, Open};
    enum Given {
        Right,
        Wrong,
        Cancelled,
    }
    for given in [Given::Right, Given::Wrong, Given::Cancelled] {
        for is_possible in [true, false] {
            for is_save_first in [true, false] {
                let mut example = Example::hidden();
                if is_possible {
                    example.give_back();
                }
                let password = match given {
                    Given::Wrong => "wrong",
                    _ => PASSWORD,
                };
                let control = JobControl::default();
                if matches!(given, Given::Cancelled) {
                    control.cancel();
                }
                let check = example.session.reveal_job(credentials(password)).unwrap();
                let save = example.session.save_job().unwrap().unwrap();
                let (revealed, saved) = thread::scope(|scope| {
                    let check = scope.spawn(|| check.run(&control));
                    let save = scope.spawn(|| save.run());
                    (check.join().unwrap(), save.join().unwrap())
                });
                let is_right = matches!(given, Given::Right);
                assert_eq!(revealed.is_ok(), is_right);
                assert_eq!(saved.is_ok(), is_possible);
                let session = &mut example.session;
                let (mut revealed, mut saved) = (revealed.ok(), saved.ok());
                for is_save in [is_save_first, !is_save_first] {
                    if is_save && let Some(saved) = saved.take() {
                        session.saved(saved);
                    } else if !is_save && let Some(revealed) = revealed.take() {
                        let is_locked = session.state() == Locked;
                        assert_eq!(session.revealed(revealed), !is_locked);
                    }
                }
                let expected = match (is_right, is_possible) {
                    (true, true) if is_save_first => Locked,
                    (true, _) => Open,
                    (false, true) => Locked,
                    (false, false) => Hidden,
                };
                assert_eq!(session.state(), expected);
                assert_eq!(session.is_saved(), is_possible);
                if is_possible {
                    assert_eq!(titles_in(&example.path), CHANGES);
                } else {
                    let content = &session.open.as_ref().unwrap().content;
                    assert_eq!(titles(&content.database), CHANGES);
                }
            }
        }
    }
}

/// The computer is shut down while a database is hidden. Both files are tried
/// once more; one is enough. If neither can be written, the changes end with
/// the program, and the file is the complete one from before.
#[test]
fn at_the_end_everything_is_tried_once_more() {
    for is_rescue_possible in [true, false] {
        let mut example = Example::hidden();
        let data = example.folder.path().join("data");
        if !is_rescue_possible {
            fs::write(&data, "no folder").unwrap();
        }
        let paths = AppPaths {
            config: example.folder.path().join("config"),
            data,
            documents: None,
        };
        let step = next_step(Occasion::SessionEnd, &Settings::default(), &example.session);
        assert_eq!(step, NextStep::Save);
        assert!(example.session.save_job().unwrap().unwrap().run().is_err());
        assert_eq!(
            after_failed_save(Occasion::SessionEnd),
            AfterFailure::Rescue
        );
        let rescued = example.session.rescue_job(&paths).unwrap().run();
        assert_eq!(rescued.is_ok(), is_rescue_possible);
        if let Ok(rescued) = rescued {
            example.session.lock_rescued(&rescued).unwrap();
            assert_eq!(titles_in(rescued.path()), CHANGES);
        }
        let (path, folder) = (example.path.clone(), example.folder.path().to_owned());
        fs::rename(folder.join("away"), folder.join("drive")).unwrap();
        drop(example.session);
        assert!(titles_in(&path).is_empty());
    }
}
