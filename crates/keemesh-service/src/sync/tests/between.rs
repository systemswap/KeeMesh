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

impl<F: FnMut(&mut Session, usize)> SessionOwner for InStep<'_, F> {
    fn receive(&self, visit: Visit) {
        let device = &mut **self.device.borrow_mut();
        device.session.receive(visit);
        device.config.note_sending(&mut device.session);
        let number = self.visits.replace(self.visits.get() + 1);
        (self.after.borrow_mut())(&mut device.session, number);
    }
}

/// Runs a sync and returns how many visits it has made.
fn sync_in_step(
    device: &mut Device,
    after: impl FnMut(&mut Session, usize),
) -> (usize, SyncResult) {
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
    let result = device.session.synced(done).unwrap();
    device
        .config
        .note_sync(&device.session, &result, SystemTime::now());
    (visits, result)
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
        let (visits, _) = sync_in_step(&mut one, |session, number| {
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
