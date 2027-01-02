//! Another program changes the working copy between any two steps of a sync, and a
//! save of the user finds it first (DB-09). Both change the state of the session.

use std::cell::{Cell, RefCell};

use super::*;
use crate::Saved;

/// Runs a sync in the thread of the test, so that nothing depends on which thread is
/// faster. `after` does something with the session directly after each visit, before
/// the sync gets its answer.
struct InStep<'a, F> {
    device: RefCell<&'a mut Device>,
    visits: Cell<usize>,
    after: RefCell<F>,
}

impl<F: FnMut(&mut Session, &mut Config, bool, usize)> SessionOwner for InStep<'_, F> {
    fn receive(&self, visit: Visit) {
        let device = &mut **self.device.borrow_mut();
        device.session.receive(visit);
        let is_sending = device.config.note_sending(&mut device.session);
        let number = self.visits.replace(self.visits.get() + 1);
        let mut after = self.after.borrow_mut();
        after(&mut device.session, &mut device.config, is_sending, number);
    }
}

/// Runs a sync and returns how many visits it has made, and its result if the database
/// is still open. `after` also learns whether the configuration has to be written.
fn sync_with_config(
    device: &mut Device,
    after: impl FnMut(&mut Session, &mut Config, bool, usize),
) -> (usize, Option<SyncResult>) {
    let request = device.request();
    let job = device.session.sync_job(request).unwrap().unwrap();
    breaks::set_clock(device.clock.clone());
    let owner = InStep {
        device: RefCell::new(device),
        visits: Cell::new(0),
        after: RefCell::new(after),
    };
    let done = job.run(&owner);
    let visits = owner.visits.get();
    let device = owner.device.into_inner();
    let result = device.session.synced(done);
    if let Some(result) = &result {
        let now = SystemTime::now();
        device.config.note_sync(&device.session, result, now);
    }
    (visits, result)
}

fn sync_in_step(device: &mut Device, mut after: impl FnMut(&mut Session, usize)) -> usize {
    sync_with_config(device, |session, _, _, number| after(session, number)).0
}

/// What another program does with the working copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outside {
    /// It adds an entry.
    Adds,
    /// It puts back the file from before the entry "first".
    PutsBack,
    /// It deletes the file.
    Deletes,
}

impl Outside {
    const ALL: [Self; 3] = [Self::Adds, Self::PutsBack, Self::Deletes];

    fn act(self, path: &Path, old: &[u8]) {
        match self {
            Self::Adds => save_with_other_program(path, PASSWORD, adding("outside")),
            Self::PutsBack => fs::write(path, old).unwrap(),
            Self::Deletes => fs::remove_file(path).unwrap(),
        }
    }
}

/// The central file has an entry that no other file has. While it is merged, the user
/// enters something, another program does something with the working copy, and the save of
/// the user finds that. Its result arrives at any later moment of the sync.
///
/// Whatever the order is, the central file never loses what it had, and at the end every
/// file has everything.
#[test]
fn a_save_that_finds_another_file_takes_nothing_from_the_target() {
    let run = |outside: Outside, found: usize, told: usize| {
        let case = format!("{outside:?}, found at {found}, told at {told}");
        let family = Family::new();
        let mut one = family.device("first", &["one"]);
        let old = fs::read(&one.path).unwrap();
        one.enter("first");
        one.sync_well();
        let target = family.target("one");
        save_with_other_program(&target, PASSWORD, adding("central"));
        let mut result: Option<Saved> = None;
        let visits = sync_in_step(&mut one, |session, number| {
            if number == found {
                add(session, "own");
                outside.act(session.path(), &old);
                let job = session.save_job().unwrap().unwrap();
                result = Some(job.run().unwrap());
            }
            if number == told
                && let Some(result) = result.take()
            {
                session.saved(result);
            }
        });
        let at_target = sorted_titles_in(&target);
        for title in ["central", "first"] {
            let is_there = at_target.contains(&title.to_owned());
            assert!(is_there, "{case}: {at_target:?}");
        }
        // The program goes on.
        if let Some(result) = result.take() {
            one.session.saved(result);
        }
        while !one.session.is_saved() {
            one.save();
        }
        one.sync_well();
        let mut expected = vec!["central", "first"];
        if found < visits {
            if outside == Outside::Adds {
                expected.push("outside");
            }
            expected.push("own");
        }
        for path in [&one.path, &target] {
            assert_eq!(sorted_titles_in(path), expected, "{case}");
        }
        assert_eq!(one.titles(), expected, "{case}");
        assert_eq!(one.session.original_path(), None, "{case}");
        visits
    };
    for outside in Outside::ALL {
        let visits = run(outside, usize::MAX, usize::MAX);
        assert!(visits >= 8, "{visits}");
        for found in 0..visits {
            // The sync looks at the file in every second visit at the latest.
            for told in (found..found + 4).chain([usize::MAX]) {
                run(outside, found, told);
            }
        }
    }
}

/// The user locks the database directly after any visit of a sync, and the next start of
/// the program has only what is in the files: the configuration is written as soon as a
/// sync says so, and a lock waits for a save. Nothing is lost, and nobody is asked.
#[test]
fn a_lock_after_any_visit_leaves_enough_for_the_next_start() {
    let run = |locked: usize, catches_up: bool| {
        let case = format!("locked after {locked}, catches up: {catches_up}");
        let family = Family::new();
        let mut one = family.device("first", &["one", "two"]);
        one.enter("first");
        one.sync_well();
        for (folder, title) in [("one", "central"), ("two", "other")] {
            save_with_other_program(&family.target(folder), PASSWORD, adding(title));
        }
        one.enter("own");
        let paths = keemesh_platform::AppPaths {
            config: family.folder.path().join("config"),
            data: family.folder.path().join("data"),
            documents: None,
        };
        one.config.register(crate::config::Registered {
            name: "Example".into(),
            path: one.path.clone(),
            key_file: None,
        });
        let store = crate::config::ConfigStore::open(&paths).0;
        let store = RefCell::new(store);
        store.borrow_mut().save_job(&one.config).run().unwrap();
        let (visits, _) = sync_with_config(&mut one, |session, config, is_sending, number| {
            if is_sending {
                store.borrow_mut().save_job(config).run().unwrap();
            }
            if number == locked {
                while let Some(job) = session.save_job().unwrap() {
                    session.saved(job.run().unwrap());
                }
                config.note_saves(session, SystemTime::now());
                store.borrow_mut().save_job(config).run().unwrap();
                session.lock().unwrap();
            }
        });
        let (_, config, _) = crate::config::ConfigStore::open(&paths);
        let mut next = Device::new(one.path.clone(), config, one.clock.clone());
        if catches_up {
            next.catch_up();
        }
        next.unlock();
        next.sync_well();
        let expected = ["central", "first", "other", "own"];
        for path in [&next.path, &family.target("one"), &family.target("two")] {
            assert_eq!(sorted_titles_in(path), expected, "{case}");
        }
        visits
    };
    let visits = run(usize::MAX, false);
    for locked in 0..visits {
        run(locked, locked % 2 == 0);
    }
}
