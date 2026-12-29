//! Syncs with real folders: several devices, each with its session, its working
//! copy and its configuration, and the targets between them.
//!
//! The breaks of the procedure are skipped, see `control::breaks`. Everything
//! else is as in the program.

mod chosen;
mod crash;
mod disks;
mod flow;
mod foreign;
mod locked;
mod long_names;
mod order;
mod places;
mod random;
mod servers;
mod visits;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    thread,
    time::SystemTime,
};

use keemesh_core::{
    crypto::NoControl,
    file,
    kdbx::{Confirmed, Limits, LockedFile, Settings},
    model::{Database, Time},
};
use keemesh_platform::testing::TestFolder;

use super::*;
use crate::{
    Session,
    config::Config,
    control::breaks,
    storage::StepWatch,
    testing::{self, PASSWORD, add, add_to, create, credentials, titles, titles_in, unlock_with},
};

/// Passes the visits to the thread of the test.
struct Owner(mpsc::Sender<Visit>);

impl SessionOwner for Owner {
    fn receive(&self, visit: Visit) {
        // The test has ended if nobody listens.
        let _ = self.0.send(visit);
    }
}

/// A computer with the program.
struct Device {
    path: PathBuf,
    password: &'static str,
    session: Session,
    config: Config,
    sign_ins: Arc<SignIns>,
    is_by_hand: bool,
    /// `None` is the real one.
    clock: Option<breaks::Skipped>,
    /// The answers of the user for the next syncs.
    agreed: Agreed,
    may_convert: bool,
    watch: Option<Arc<StepWatch>>,
}

/// Several computers that can reach the same folders.
struct Family {
    folder: TestFolder,
    clock: breaks::Skipped,
}

impl Family {
    fn new() -> Self {
        let folder = TestFolder::new();
        for name in ["one", "two"] {
            fs::create_dir(folder.path().join(name)).unwrap();
        }
        Self {
            folder,
            clock: breaks::Skipped::default(),
        }
    }

    /// The file of a target.
    fn target(&self, folder: &str) -> PathBuf {
        self.folder.path().join(folder).join("Shared.kdbx")
    }

    fn working_copy(&self, name: &str) -> PathBuf {
        self.folder.path().join(format!("{name}.kdbx"))
    }

    /// A computer with these targets. The first one creates the database, and the
    /// others get a copy of its file.
    fn device(&self, name: &str, targets: &[&str]) -> Device {
        self.device_with(name, PASSWORD, targets)
    }

    /// The same for a database with another password, whose file is there.
    fn device_with(&self, name: &str, password: &'static str, targets: &[&str]) -> Device {
        let path = self.working_copy(name);
        let first = self.working_copy("first");
        if name != "first" {
            if !first.exists() {
                create(&first);
            }
            fs::copy(&first, &path).unwrap();
        }
        if !path.exists() {
            create(&path);
        }
        let mut device = Device::new(path, Config::default(), Some(Arc::clone(&self.clock)));
        device.password = password;
        for target in targets {
            device.add_target(&self.target(target));
        }
        device.unlock();
        device
    }
}

impl Device {
    /// The program has just started.
    fn new(path: PathBuf, config: Config, clock: Option<breaks::Skipped>) -> Self {
        Self {
            session: Session::new(path.clone()),
            path,
            password: PASSWORD,
            config,
            clock,
            agreed: Agreed::default(),
            may_convert: false,
            watch: None,
            sign_ins: testing::no_sign_ins(),
            is_by_hand: false,
        }
    }

    fn add_target(&mut self, path: &Path) -> TargetId {
        let place = TargetPlace::LocalPath(path.to_owned());
        self.config.add_target(&self.path, place).unwrap()
    }

    /// The user adds an entry, and it is saved.
    fn enter(&mut self, title: &str) {
        add(&mut self.session, title);
        self.save();
    }

    fn save(&mut self) {
        if let Some(job) = self.session.save_job().unwrap() {
            self.session.saved(job.run().unwrap());
        }
        self.config.note_saves(&self.session, SystemTime::now());
    }

    fn request(&self) -> SyncRequest {
        let mut targets = self.config.sync_targets(&self.session);
        for target in &mut targets {
            let agreed = &mut target.agreed;
            agreed.create_again |= self.agreed.create_again;
            agreed.replace_unreadable |= self.agreed.replace_unreadable;
            agreed.other_clock |= self.agreed.other_clock;
            agreed.conversion |= self.agreed.conversion;
        }
        SyncRequest {
            targets,
            rules: Arc::new(NoRules),
            sign_ins: Arc::clone(&self.sign_ins),
            is_by_hand: self.is_by_hand,
            confirmed: Confirmed::nothing(),
            may_convert: self.may_convert,
        }
    }

    fn sync(&mut self) -> SyncResult {
        self.sync_while(|_, _| {}).unwrap()
    }

    /// Runs a sync. `act` does something with the session before each visit,
    /// which it gets by its number.
    fn sync_while(&mut self, act: impl FnMut(&mut Session, usize)) -> Option<SyncResult> {
        let request = self.request();
        let mut job = self.session.sync_job(request).unwrap().unwrap();
        if let Some(watch) = &self.watch {
            job.watch = Arc::clone(watch);
        }
        self.run(job, act)
    }

    fn run(
        &mut self,
        job: SyncJob,
        mut act: impl FnMut(&mut Session, usize),
    ) -> Option<SyncResult> {
        let clock = self.clock.clone();
        let (sender, visits) = mpsc::channel();
        let done = thread::scope(|scope| {
            let sync = scope.spawn(move || {
                breaks::set_clock(clock);
                job.run(&Owner(sender))
            });
            for (number, visit) in visits.into_iter().enumerate() {
                act(&mut self.session, number);
                self.session.receive(visit);
            }
            sync.join().unwrap()
        });
        let result = self.session.synced(done)?;
        self.config
            .note_sync(&self.session, &result, SystemTime::now());
        Some(result)
    }

    /// Runs a sync that has to succeed everywhere.
    fn sync_well(&mut self) -> SyncResult {
        let result = self.sync();
        assert_eq!(result.problem, None);
        assert_eq!(codes(&result), vec!["synced"; result.targets.len()]);
        result
    }

    /// Sends the working copy of the locked database.
    fn catch_up(&mut self) -> SyncResult {
        let targets = self.config.sync_targets(&self.session);
        let job = self
            .session
            .catch_up_job(targets, Arc::new(NoRules), Arc::clone(&self.sign_ins));
        let mut job = job.unwrap();
        if let Some(watch) = &self.watch {
            job.watch = Arc::clone(watch);
        }
        let clock = self.clock.clone();
        let run = move || {
            breaks::set_clock(clock);
            job.run()
        };
        let done = thread::spawn(run).join().unwrap();
        let result = self.session.synced(done).unwrap();
        self.config
            .note_sync(&self.session, &result, SystemTime::now());
        result
    }

    fn titles(&self) -> Vec<String> {
        let mut titles = titles(self.session.database().unwrap());
        titles.sort();
        titles
    }

    /// The states from the configuration.
    fn statuses(&self) -> Vec<&str> {
        let targets = self.config.targets(self.session.path()).iter();
        targets
            .map(|target| target.status().unwrap_or("-"))
            .collect()
    }

    fn unlock(&mut self) {
        let unlocked = unlock_with(&self.session, self.password);
        assert!(self.session.unlocked(unlocked));
    }
}

/// Another program opens a file, changes it and saves it. Every program but this
/// one takes a new salt for that (KDBX-13a).
fn save_with_other_program(path: &Path, password: &str, change: impl FnOnce(&mut Database, Time)) {
    save_with_other_settings(path, password, password, |_| {}, change);
}

fn save_with_other_settings(
    path: &Path,
    password: &str,
    new_password: &str,
    set: impl FnOnce(&mut Settings),
    change: impl FnOnce(&mut Database, Time),
) {
    let data = fs::read(path).unwrap();
    let locked = LockedFile::read(&data, &Limits::DESKTOP).unwrap();
    let key = credentials(password).into_key(false).unwrap();
    let key = locked
        .derive_key(&key, &Confirmed::nothing(), &NoControl)
        .unwrap();
    let mut opened = file::open(&locked, &key, &Limits::DESKTOP).unwrap();
    change(&mut opened.database, Time::now());
    set(&mut opened.settings);
    let key = credentials(new_password).into_key(true).unwrap();
    let key = opened.settings.renew_key(&key, &NoControl).unwrap();
    let file = file::save(&opened.database, &opened.settings, &key, &Limits::DESKTOP);
    fs::write(path, file.unwrap()).unwrap();
}

/// A change for [`save_with_other_program`].
fn adding(title: &str) -> impl FnOnce(&mut Database, Time) {
    move |database, now| add_to(database, title, now).unwrap()
}

fn codes(result: &SyncResult) -> Vec<&'static str> {
    let states = result.targets.iter().map(|target| target.state.code());
    states.collect()
}

/// The titles in a file, sorted.
fn sorted_titles_in(path: &Path) -> Vec<String> {
    let mut titles = titles_in(path);
    titles.sort();
    titles
}
