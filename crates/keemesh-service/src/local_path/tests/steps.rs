//! Every step of a change fails or never ends. Whoever has called knows
//! afterwards whether something can have happened (SYNC-29b).

use std::{
    collections::BTreeMap,
    sync::{
        Mutex,
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use keemesh_sync::target::TargetError;

use super::*;
use crate::local_path::worker::Patience;

type Change = fn(&mut LocalPath, &JobControl) -> Result<()>;

/// The only change for which there is no database.
const CREATE: &str = "create the database";

/// Every call that changes something, with the number of its steps.
const CHANGES: [(&str, u32, Change); 7] = [
    ("create", 6, |target, control| {
        target.write(Place::Beside("new"), NEW, Condition::IfMissing, control)
    }),
    (CREATE, 6, |target, control| {
        target.write(Place::Database, NEW, Condition::IfMissing, control)
    }),
    ("overwrite", 3, |target, control| {
        target.write(Place::Database, NEW, Condition::OverwriteUnseen, control)
    }),
    ("replace", 2, |target, control| {
        target.rename(
            Place::Beside("other"),
            Place::Database,
            Existing::Replace,
            control,
        )
    }),
    ("rename", 2, |target, control| {
        target.rename(
            Place::Beside("other"),
            Place::Beside("free"),
            Existing::Keep,
            control,
        )
    }),
    ("set aside", 2, |target, control| {
        target.rename(
            Place::Database,
            Place::Beside("free"),
            Existing::Keep,
            control,
        )
    }),
    ("delete", 1, |target, control| {
        target.delete(Place::Beside("other"), control)
    }),
];

fn example(name: &str) -> Example {
    let example = if name == CREATE {
        Example::empty()
    } else {
        Example::new()
    };
    fs::write(example.path("other"), "other").unwrap();
    example
}

fn contents(example: &Example) -> BTreeMap<String, Vec<u8>> {
    let read = |name: String| (name.clone(), fs::read(example.path(&name)).unwrap());
    example.names().into_iter().map(read).collect()
}

/// A target at which `act` runs before the step with this number.
fn target(
    example: &Example,
    number: u32,
    act: impl Fn() -> io::Result<()> + Send + Sync + 'static,
) -> (LocalPath, Arc<AtomicU32>) {
    let next = Arc::new(AtomicU32::new(0));
    let count = Arc::clone(&next);
    let watch = move |_| {
        if next.fetch_add(1, Ordering::Relaxed) == number {
            act()
        } else {
            Ok(())
        }
    };
    (
        example.target_with(example.destination(&example.path(NAME)), watch),
        count,
    )
}

#[test]
fn an_error_says_whether_something_has_happened() {
    let kinds = [
        (io::ErrorKind::StorageFull, TargetError::Full),
        (io::ErrorKind::PermissionDenied, TargetError::NotAllowed),
        (io::ErrorKind::TimedOut, TargetError::NotReachable),
    ];
    for (name, steps, change) in CHANGES {
        for number in 0..=steps {
            for (kind, expected) in kinds {
                let example = example(name);
                let before = contents(&example);
                let (mut target, count) = target(&example, number, move || Err(kind.into()));
                let result = change(&mut target, &example.control);
                let after = contents(&example);
                let what = format!("{name}, step {number}");
                match result {
                    Ok(()) => assert_ne!(before, after, "{what}"),
                    // Everything can have happened.
                    Err(TargetError::Unknown) => {}
                    Err(error) => {
                        assert_eq!(error, expected, "{what}");
                        assert_eq!(before, after, "{what}");
                    }
                }
                // A file that is overwritten is completed whatever anybody says.
                let is_completed = name == "overwrite" && number > 0;
                let is_done = number == steps || is_completed;
                assert_eq!(result.is_ok(), is_done, "{what}");
                let expected = if is_done { steps } else { number + 1 };
                assert_eq!(count.load(Ordering::Relaxed), expected, "{what}");
                // A new file is removed again. Another one has its new name.
                let is_new = ["create", CREATE].contains(&name);
                let is_unknown = !is_done && number > 0 && !is_new;
                assert_eq!(result == Err(TargetError::Unknown), is_unknown, "{what}");
            }
        }
    }
}

/// A cancellation in the middle of a change either undoes it or completes it.
#[test]
fn a_cancellation_leaves_nothing_half_done() {
    for (name, steps, change) in CHANGES {
        for number in 0..=steps {
            let example = example(name);
            let before = contents(&example);
            let control = Arc::new(JobControl::default());
            let (mut target, _) = target(&example, number, {
                let control = Arc::clone(&control);
                move || {
                    control.cancel();
                    // The caller passes it on within this time.
                    thread::sleep(Duration::from_millis(120));
                    Ok(())
                }
            });
            let result = change(&mut target, &control);
            let after = contents(&example);
            let what = format!("{name}, step {number}: {result:?}");
            match result {
                Ok(()) => assert_ne!(before, after, "{what}"),
                Err(error) => {
                    assert_eq!(error, TargetError::Cancelled, "{what}");
                    assert_eq!(before, after, "{what}");
                }
            }
            if name == "overwrite" && result.is_ok() {
                assert_eq!(after[NAME], NEW);
            }
        }
    }
}

/// The server does not answer any more in the middle of a change.
#[test]
fn a_change_that_hangs_has_an_unknown_result() {
    const SHORT: Patience = Patience {
        slices: 3,
        slices_after_cancellation: 1,
    };
    for (name, steps, change) in CHANGES {
        for number in 0..steps {
            let example = example(name);
            let (release, wait) = mpsc::channel::<()>();
            let wait = Mutex::new(wait);
            let count = AtomicU32::new(0);
            let watch: Arc<StepWatch> = Arc::new(move |_| {
                if count.fetch_add(1, Ordering::Relaxed) == number {
                    let _ = wait.lock().unwrap().recv();
                }
                Ok(())
            });
            let destination = example.destination(&example.path(NAME));
            let find =
                |destination| LocalPath::find_with(destination, &watch, SHORT, &example.control);
            let mut target = find(destination.clone());
            let what = format!("{name}, step {number}");
            let result = change(&mut target, &example.control);
            assert_eq!(result, Err(TargetError::Unknown), "{what}");
            // Neither this sync nor the next one gets near it.
            let not_reachable = Some(TargetError::NotReachable);
            let control = &example.control;
            assert_eq!(target.look(Place::Database, control).err(), not_reachable);
            let mut next = find(destination.clone());
            assert_eq!(next.name(), NAME);
            assert_eq!(next.look(Place::Database, control).err(), not_reachable);

            // The server is back and carries it out.
            release.send(()).unwrap();
            while find(destination.clone())
                .look(Place::Beside("other"), control)
                .err()
                == not_reachable
            {
                thread::sleep(Duration::from_millis(20));
            }
            let done = super::steps::example(name);
            change(&mut done.target(), &done.control).unwrap();
            assert_eq!(contents(&example), contents(&done), "{what}");
        }
    }
}
