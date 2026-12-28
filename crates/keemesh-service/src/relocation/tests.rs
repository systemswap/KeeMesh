//! Whatever fails and whenever the program ends: the file under the registered
//! name is complete, and nothing that somebody has written is lost.

use std::{cell::Cell, fs};

use keemesh_platform::testing::{FolderTrash, TestFolder};

use super::*;
use crate::{
    Removal, Removed, Session,
    config::{Config, ConfigStore, Registered},
    storage::Step,
    sync::{NoRules, SyncRequest, TargetPlace},
    testing::{add, create, open, titles, titles_in},
};

/// An open database that is registered, with a central file.
struct Place {
    folder: TestFolder,
    paths: AppPaths,
    from: PathBuf,
    to: PathBuf,
    session: Session,
    store: ConfigStore,
    config: Config,
}

impl Place {
    fn new() -> Self {
        let folder = TestFolder::new();
        let path = |name| folder.path().join(name);
        for name in ["old", "new", "central"] {
            fs::create_dir(path(name)).unwrap();
        }
        let paths = AppPaths {
            config: path("config"),
            data: path("data"),
            documents: None,
        };
        let from = path("old").join("Family.kdbx");
        let mut session = open(&from);
        add(&mut session, "Mail");
        save(&mut session);
        let (mut store, mut config, _) = ConfigStore::open(&paths);
        config.register(Registered {
            name: "Our family".into(),
            path: from.clone(),
            key_file: Some("key".into()),
        });
        let central = TargetPlace::LocalPath(path("central").join("Family.kdbx"));
        config.add_target(&from, central).unwrap();
        store.save_job(&config).run().unwrap();
        Self {
            to: path("new").join("Family.kdbx"),
            paths,
            from,
            session,
            store,
            config,
            folder,
        }
    }

    fn job(&self) -> RelocateJob {
        let job = self.session.relocate_job(self.to.clone(), &self.config);
        job.unwrap().unwrap()
    }

    fn run(&self) -> Result<Relocated> {
        self.job().run_in(&self.paths)
    }

    /// Everything until the user is asked about the former file.
    fn relocate(&mut self) -> Former {
        let done = self.run().unwrap();
        let former = self.session.relocated(done).unwrap();
        self.config.relocate(&self.from, &self.to);
        self.store.save_job(&self.config).run().unwrap();
        former
    }

    /// What the next start of the program finds: the only registered database
    /// with its central file.
    fn after_a_restart(&self) -> Vec<String> {
        let (_, config, _) = ConfigStore::open(&self.paths);
        let [database] = &*config.databases else {
            panic!("{:?}", config.databases);
        };
        assert_eq!(database.name, "Our family");
        assert_eq!(config.targets(&database.path).len(), 1);
        titles_in(&database.path)
    }

    fn names(&self, folder: &str) -> Vec<String> {
        let entries = fs::read_dir(self.folder.path().join(folder)).unwrap();
        let names = entries.map(|entry| entry.unwrap().file_name());
        names.map(|name| name.into_string().unwrap()).collect()
    }

    /// The database goes on as if nobody had tried to move it.
    fn assert_as_before(&mut self) {
        assert_eq!(self.names("new"), [""; 0]);
        assert_eq!(self.names("old"), ["Family.kdbx"]);
        assert_eq!(self.after_a_restart(), ["Mail"]);
        add(&mut self.session, "Bank");
        assert_eq!(save(&mut self.session), crate::SaveReport::Done);
        assert_eq!(self.after_a_restart(), ["Mail", "Bank"]);
    }
}

fn save(session: &mut Session) -> crate::SaveReport {
    let job = session.save_job().unwrap().unwrap();
    session.saved(job.run().unwrap())
}

/// Lets the step with this number do something, and says how many there were.
struct AtStep<F> {
    wanted: usize,
    seen: Cell<usize>,
    act: F,
}

impl<F: Fn(Step) -> io::Result<()>> AtStep<F> {
    fn new(wanted: usize, act: F) -> Self {
        Self {
            wanted,
            seen: Cell::new(0),
            act,
        }
    }

    fn run(&self, place: &Place) -> Result<Relocated> {
        let watch = |step| {
            self.seen.set(self.seen.get() + 1);
            if self.seen.get() > self.wanted {
                (self.act)(step)
            } else {
                Ok(())
            }
        };
        place.job().run_with(&place.paths, &watch)
    }

    fn was_reached(&self) -> bool {
        self.seen.get() > self.wanted
    }
}

#[test]
fn the_database_goes_on_at_the_new_place() {
    let mut place = Place::new();
    let before = fs::read(&place.from).unwrap();
    let former = place.relocate();
    assert_eq!(fs::read(&place.to).unwrap(), before);
    assert_eq!(former.path(), place.from);
    assert_eq!(place.session.path(), place.to);
    assert_eq!(place.config.databases[0].key_file, Some("key".into()));
    // It stays open, and every change goes to the new file only.
    add(&mut place.session, "Bank");
    assert_eq!(save(&mut place.session), crate::SaveReport::Done);
    assert_eq!(place.after_a_restart(), ["Mail", "Bank"]);
    assert_eq!(fs::read(&place.from).unwrap(), before);
    assert_eq!(place.names("new"), ["Family.kdbx"]);
}

#[test]
fn a_step_that_fails_changes_nothing() {
    let mut reached = 0;
    for wanted in 0.. {
        let mut place = Place::new();
        let step = AtStep::new(wanted, |_| Err(io::ErrorKind::StorageFull.into()));
        let result = step.run(&place);
        if !step.was_reached() {
            result.unwrap();
            break;
        }
        assert_eq!(result.unwrap_err().code(), "write-full", "step {wanted}");
        place.assert_as_before();
        reached += 1;
    }
    assert!(reached > 6, "there are more steps than {reached}");
}

#[test]
fn an_end_of_the_program_at_any_step_leaves_a_complete_file() {
    let mut reached = 0;
    for wanted in 0.. {
        let place = Place::new();
        let found = Cell::new(false);
        let step = AtStep::new(wanted, |_| {
            // What is on the disk now is what the next start finds.
            found.set(place.after_a_restart() == ["Mail"]);
            Err(io::ErrorKind::Other.into())
        });
        let _ = step.run(&place);
        if !step.was_reached() {
            break;
        }
        assert!(found.get(), "step {wanted}");
        reached += 1;
    }
    assert!(reached > 6);

    // After the copy, and after the configuration is written.
    let mut place = Place::new();
    let done = place.run().unwrap();
    assert_eq!(place.after_a_restart(), ["Mail"]);
    place.session.relocated(done).unwrap();
    assert_eq!(place.after_a_restart(), ["Mail"]);
    place.config.relocate(&place.from, &place.to);
    place.store.save_job(&place.config).run().unwrap();
    assert_eq!(place.after_a_restart(), ["Mail"]);
    fs::remove_file(&place.from).unwrap();
    assert_eq!(place.after_a_restart(), ["Mail"]);
}

#[test]
fn a_change_from_outside_at_any_step_is_not_lost() {
    let mut reached = 0;
    for wanted in 0.. {
        let place = Place::new();
        let step = AtStep::new(wanted, |_| {
            let mut other = open(&place.from);
            if titles(other.database().unwrap()).len() < 2 {
                add(&mut other, "From outside");
                save(&mut other);
            }
            Ok(())
        });
        let result = step.run(&place);
        if !step.was_reached() {
            break;
        }
        assert_eq!(result.unwrap_err(), Error::Changed, "step {wanted}");
        assert_eq!(titles_in(&place.from), ["Mail", "From outside"]);
        assert_eq!(place.names("new"), [""; 0]);
        reached += 1;
    }
    assert!(reached > 6);
}

#[test]
fn a_file_that_was_changed_before_is_not_copied() {
    let place = Place::new();
    let mut other = open(&place.from);
    add(&mut other, "From outside");
    save(&mut other);
    assert_eq!(place.run().unwrap_err(), Error::Changed);
    fs::remove_file(&place.from).unwrap();
    assert_eq!(place.run().unwrap_err().code(), "read-not-found");
    assert_eq!(place.names("new"), [""; 0]);
}

#[test]
fn an_existing_file_is_never_replaced() {
    let mut place = Place::new();
    fs::write(&place.to, b"mine").unwrap();
    assert_eq!(place.run().unwrap_err().code(), "write-exists");
    assert_eq!(fs::read(&place.to).unwrap(), b"mine");
    // Neither one that appears at the last moment.
    fs::remove_file(&place.to).unwrap();
    let appear = |step| {
        if step == Step::Rename {
            fs::write(&place.to, b"mine")?;
        }
        Ok(())
    };
    let result = place.job().run_with(&place.paths, &appear);
    assert_eq!(result.unwrap_err().code(), "write-exists");
    assert_eq!(fs::read(&place.to).unwrap(), b"mine");
    // The present place is taken as well.
    place.to.clone_from(&place.from);
    assert_eq!(place.run().unwrap_err().code(), "write-exists");
    assert_eq!(titles_in(&place.from), ["Mail"]);
}

#[test]
fn a_copy_that_is_not_like_the_database_is_not_used() {
    for content in [b"other".to_vec(), other_database()] {
        let mut place = Place::new();
        let spoil = |step| {
            if step == Step::Loaded {
                fs::write(&place.to, &content)?;
            }
            Ok(())
        };
        let result = place.job().run_with(&place.paths, &spoil);
        assert_eq!(result.unwrap_err().code(), "write-not-proven");
        // Somebody else has written that. It is not ours to delete.
        assert_eq!(fs::read(&place.to).unwrap(), content);
        fs::remove_file(&place.to).unwrap();
        place.assert_as_before();
    }
}

#[test]
fn a_file_that_is_not_like_the_database_is_not_enough() {
    // The copy is like the file, but the file is not like the open database.
    let mut place = Place::new();
    let mut job = place.job();
    let mut other = job.database.copy().unwrap();
    other.root.entries.clear();
    job.database = Arc::new(other);
    let result = job.run_in(&place.paths);
    assert_eq!(result.unwrap_err().code(), "write-not-proven");
    place.assert_as_before();
}

#[test]
fn nothing_is_copied_or_used_while_a_sync_works_with_the_file() {
    let mut place = Place::new();
    let done = place.run().unwrap();
    let request = SyncRequest {
        targets: Vec::new(),
        rules: Arc::new(NoRules),
        confirmed: Confirmed::nothing(),
        may_convert: false,
    };
    let sync = place.session.sync_job(request).unwrap();
    assert!(sync.is_some());
    let job = place.session.relocate_job(place.to.clone(), &place.config);
    assert!(job.unwrap().is_none());
    place.session.relocated(done).unwrap_err().undo();
    place.session.sync_lost();
    place.assert_as_before();
}

fn other_database() -> Vec<u8> {
    let folder = TestFolder::new();
    let path = folder.path().join("a.kdbx");
    create(&path);
    fs::read(path).unwrap()
}

#[test]
fn the_place_of_a_central_file_is_refused_also_while_it_is_missing() {
    let mut place = Place::new();
    place.to = place.folder.path().join("central").join("Family.kdbx");
    assert_eq!(place.run().unwrap_err(), Error::IsSyncTarget);
    // The target of another database, and another way to the same place.
    place
        .config
        .register(registered(&place.folder.path().join("Work.kdbx")));
    let target = place.folder.path().join("new/../new/Work.kdbx");
    let of_work = place.folder.path().join("Work.kdbx");
    place
        .config
        .add_target(&of_work, TargetPlace::LocalPath(target))
        .unwrap();
    place.to = place.folder.path().join("new").join("Work.kdbx");
    assert_eq!(place.run().unwrap_err(), Error::IsSyncTarget);
    assert_eq!(place.names("central"), [""; 0]);
    assert_eq!(place.names("new"), [""; 0]);
}

fn registered(path: &Path) -> Registered {
    Registered {
        name: "Work".into(),
        path: path.to_owned(),
        key_file: None,
    }
}

#[test]
fn only_a_missing_data_folder_is_created() {
    let mut place = Place::new();
    place.to = place.paths.data.join("Family.kdbx");
    place.relocate();
    assert_eq!(titles_in(&place.to), ["Mail"]);
    let mut place = Place::new();
    place.to = place.folder.path().join("nowhere").join("Family.kdbx");
    assert_eq!(place.run().unwrap_err().code(), "write-not-found");
}

#[test]
fn nothing_is_copied_before_it_is_saved() {
    let mut place = Place::new();
    add(&mut place.session, "Bank");
    let job = place
        .session
        .relocate_job(place.to.clone(), &Config::default());
    assert_eq!(job.unwrap_err(), Error::NotSaved);
    place.session.discard();
    let job = place
        .session
        .relocate_job(place.to.clone(), &Config::default());
    assert_eq!(job.unwrap_err(), Error::Locked);
}

#[test]
fn a_copy_of_an_older_state_is_not_used() {
    // The database was locked meanwhile.
    let mut place = Place::new();
    let done = place.run().unwrap();
    place.session.lock().unwrap();
    place.session.relocated(done).unwrap_err().undo();
    assert_eq!(place.session.path(), place.from);
    assert_eq!(place.names("new"), [""; 0]);
    // It was saved in the present file.
    let mut place = Place::new();
    let done = place.run().unwrap();
    add(&mut place.session, "Bank");
    save(&mut place.session);
    place.session.relocated(done).unwrap_err().undo();
    assert_eq!(place.session.path(), place.from);
    assert_eq!(place.names("new"), [""; 0]);
    assert_eq!(place.after_a_restart(), ["Mail", "Bank"]);
    // A change that is only in memory is saved in the copy.
    let done = place.run().unwrap();
    add(&mut place.session, "Shop");
    place.session.relocated(done).unwrap();
    save(&mut place.session);
    assert_eq!(titles_in(&place.to), ["Mail", "Bank", "Shop"]);
}

#[test]
fn a_copy_that_somebody_has_changed_is_not_deleted() {
    let mut place = Place::new();
    let done = place.run().unwrap();
    let mut other = open(&place.to);
    add(&mut other, "From outside");
    save(&mut other);
    place.session.lock().unwrap();
    place.session.relocated(done).unwrap_err().undo();
    assert_eq!(titles_in(&place.to), ["Mail", "From outside"]);
}

#[test]
fn the_way_back_leads_to_the_former_file() {
    for is_locked in [false, true] {
        let mut place = Place::new();
        let done = place.run().unwrap();
        let former = place.session.relocated(done).unwrap();
        place.config.relocate(&place.from, &place.to);
        // The configuration could not be written.
        if is_locked {
            place.session.lock().unwrap();
        } else {
            add(&mut place.session, "Bank");
        }
        assert!(place.session.back_to(&former));
        place.config.relocate(&place.to, &place.from);
        assert_eq!(place.session.path(), place.from);
        if !is_locked {
            assert_eq!(save(&mut place.session), crate::SaveReport::Done);
            assert_eq!(place.after_a_restart(), ["Mail", "Bank"]);
        }
        assert_eq!(titles_in(&place.to), ["Mail"]);
    }
}

#[test]
fn there_is_no_way_back_to_an_older_state() {
    let mut place = Place::new();
    let former = place.relocate();
    add(&mut place.session, "Bank");
    save(&mut place.session);
    assert!(!place.session.back_to(&former));
    assert_eq!(place.session.path(), place.to);
}

#[test]
fn the_former_file_goes_only_with_the_content_that_was_copied() {
    let mut place = Place::new();
    let trash = TestFolder::new();
    let bin = FolderTrash::new(trash.path().to_owned());
    let former = place.relocate();
    // The new file has changes already. They say nothing about the former one.
    add(&mut place.session, "Bank");
    save(&mut place.session);
    let Removal::File(file) = former.removal_job().run().unwrap() else {
        panic!("it is no link");
    };
    let mut other = open(&place.from);
    add(&mut other, "From outside");
    save(&mut other);
    let result = former.trash_job(file).unwrap().run(&bin);
    assert_eq!(result.unwrap_err(), Error::Changed);
    assert_eq!(former.removal_job().run().unwrap_err(), Error::Changed);
    assert_eq!(titles_in(&place.from), ["Mail", "From outside"]);
    assert_eq!(trash.names(), [""; 0]);

    let mut place = Place::new();
    let former = place.relocate();
    let Removal::File(file) = former.removal_job().run().unwrap() else {
        panic!("it is no link");
    };
    let result = former.trash_job(file).unwrap().run(&bin).unwrap();
    assert!(matches!(result, Removed::InTrash));
    assert_eq!(place.names("old"), [""; 0]);
    assert_eq!(place.after_a_restart(), ["Mail"]);
}

#[test]
fn a_file_that_others_may_use_is_noticed() {
    let mut place = Place::new();
    assert!(!place.relocate().is_shared());
    // The folder of a sync program.
    let mut place = Place::new();
    fs::write(place.folder.path().join("old").join(".stfolder"), b"").unwrap();
    assert!(place.relocate().is_shared());
    // The target of another database.
    let mut place = Place::new();
    let work = place.folder.path().join("Work.kdbx");
    let from = TargetPlace::LocalPath(place.from.clone());
    place.config.register(registered(&work));
    place.config.add_target(&work, from).unwrap();
    let done = place.run().unwrap();
    assert!(place.session.relocated(done).unwrap().is_shared());
}

#[test]
fn everything_that_is_remembered_goes_along() {
    let mut place = Place::new();
    let group = keemesh_core::model::Uuid::new_random().unwrap();
    place
        .config
        .set_expanded_groups(&place.from, [group].into());
    // An entry for a file that was at the new place once.
    place.config.register(registered(&place.to));
    let from = place.config.targets(&place.from).to_vec();
    place.config.relocate(&place.from, &place.to);
    let [database] = &*place.config.databases else {
        panic!("one of them is the same file");
    };
    assert_eq!((&*database.name, &database.path), ("Our family", &place.to));
    assert_eq!(place.config.targets(&place.to), from);
    assert!(place.config.expanded_groups(&place.to).is_some());
    assert!(place.config.expanded_groups(&place.from).is_none());
    // To the same place: nothing gets lost.
    place.config.relocate(&place.to, &place.to);
    assert_eq!(place.config.targets(&place.to), from);
}
