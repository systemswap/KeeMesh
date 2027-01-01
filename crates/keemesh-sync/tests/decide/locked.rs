//! What can be done without the master password (SYNC-07).

use keemesh_sync::{
    decide::{BeforeLook, LockedLoad, after_load_while_locked, before_look_while_locked},
    fingerprint::{Fingerprint, Known},
    status::Status,
};

use crate::{BOTH, NOTHING_TOLD, NOW, at, check, sum};

/// Contents are numbers. The working copy is always number 1.
#[derive(Debug)]
struct Case {
    arrived: Option<u8>,
    includes: Option<u8>,
    fingerprint: Option<u8>,
    loaded: u8,
    /// Whether it is what has arrived of a file from here.
    is_from_here: bool,
}

fn all_cases() -> Vec<Case> {
    let mut cases = Vec::new();
    let some = [None, Some(1), Some(2), Some(3)];
    for arrived in some {
        for includes in some {
            for fingerprint in some {
                for loaded in [1, 2, 3] {
                    cases.extend(BOTH.map(|is_from_here| Case {
                        arrived,
                        includes,
                        fingerprint,
                        loaded,
                        is_from_here,
                    }));
                }
            }
        }
    }
    cases
}

impl Case {
    fn known(&self) -> Known {
        Known {
            fingerprint: self.fingerprint.map(|number| Fingerprint {
                look: NOTHING_TOLD,
                seen_at: Some(at(NOW)),
                checksum: sum(number),
                is_old_format: false,
            }),
            arrived: self.arrived.map(sum),
            includes: self.includes.map(sum),
            sent: None,
        }
    }

    fn has_changes(&self) -> bool {
        self.arrived != Some(1)
    }
}

#[test]
fn only_a_working_copy_that_has_what_the_target_has_is_sent() {
    check(
        &all_cases(),
        &[
            (
                "everything has arrived",
                |it| !it.has_changes(),
                BeforeLook::Nothing,
            ),
            (
                "there are changes, and the file is a later state of what the target has",
                |it| it.has_changes() && it.includes == Some(1),
                BeforeLook::Look,
            ),
            (
                "it is another file, for example an older one from a backup",
                |it| it.has_changes() && it.includes.is_some_and(|it| it != 1),
                BeforeLook::Stop(Status::Locked),
            ),
            (
                "it is not known which file it is",
                |it| it.has_changes() && it.includes.is_none(),
                BeforeLook::Stop(Status::Locked),
            ),
        ],
        |case| before_look_while_locked(&case.known(), sum(1)),
    );
}

#[test]
fn only_the_known_version_is_replaced() {
    check(
        &all_cases(),
        &[
            (
                "the working copy is there already",
                |it| it.loaded == 1,
                LockedLoad::UpToDate,
            ),
            (
                "the target still has the known version",
                |it| it.loaded != 1 && it.fingerprint == Some(it.loaded),
                LockedLoad::Write,
            ),
            (
                "it is what has arrived of a file from here",
                |it| it.loaded != 1 && it.fingerprint != Some(it.loaded) && it.is_from_here,
                LockedLoad::Write,
            ),
            (
                "another device has written",
                |it| it.loaded != 1 && it.fingerprint != Some(it.loaded) && !it.is_from_here,
                LockedLoad::Stop(Status::Locked),
            ),
        ],
        |case| {
            let (loaded, known) = (sum(case.loaded), case.known());
            after_load_while_locked(loaded, case.is_from_here, &known, sum(1))
        },
    );
}
