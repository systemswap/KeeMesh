//! Files that have arrived only in part (SYNC-26, SYNC-29a).

use keemesh_sync::{
    decide::Agreed,
    fingerprint::Checksum,
    status::{Problem, Question, Status},
    target::TargetError,
};

use super::{HALVING, NOTHING, SHARE, Scene, WEBDAV, overwritten, trouble};
use crate::{
    connection::{Call, Link, Trouble},
    format::{HEADER, SIZE},
};

/// Every way on which the file is written in its place.
const IN_PLACE: [Link; 2] = [
    WEBDAV,
    Link {
        overwrites_directly: true,
        ..SHARE
    },
];

/// The connection breaks in the middle of the file, and nobody is there any more.
fn break_off(scene: &Scene, device: usize) {
    scene.script([
        trouble(Call::WriteDatabase, Trouble::Half),
        trouble(
            Call::LookDatabase,
            Trouble::Fails(TargetError::NotReachable),
        ),
    ]);
    assert_eq!(scene.sync(device), [Status::NotReachable]);
    scene.assert_script_is_over();
    assert_eq!(scene.file(0).unwrap().content.len(), SIZE / 2);
    scene.wait(3600);
}

fn is_unreadable(status: &[Status]) -> bool {
    matches!(status, [Status::Failed(Problem::Unreadable(_))])
}

/// The device that has sent it puts it right with its next sync, and nobody is asked
/// for that. The other devices leave it alone until then.
#[test]
fn half_a_file_is_replaced_by_the_device_that_has_sent_it() {
    for link in IN_PLACE {
        for is_changed in [false, true] {
            let scene = Scene::in_sync(link);
            scene.enter(0, "from device 0");
            break_off(&scene, 0);
            let half = scene.file(0).unwrap().content;

            scene.enter(1, "from device 1");
            assert!(is_unreadable(&scene.sync(1)), "{link:?}");
            assert_eq!(scene.file(0).unwrap().content, half);

            // The program can have ended in the meantime, and the user can have gone
            // on.
            scene.devices[0].restart();
            if is_changed {
                scene.enter(0, "once more from device 0");
            }
            assert_eq!(scene.sync(0), [Status::Synced], "{link:?}");
            assert_eq!(scene.sync(1), [Status::Synced], "{link:?}");
            assert!(scene.has_target(0, "from device 0"));
            assert!(scene.has_target(0, "from device 1"));
            assert_eq!(scene.has_target(0, "once more from device 0"), is_changed);
            assert_eq!(scene.others(0), [""; 0]);
        }
    }
}

/// The same several times in a row, each time with something new.
#[test]
fn every_file_that_was_sent_is_known_again() {
    for link in IN_PLACE {
        let scene = Scene::in_sync(link);
        for turn in 0..3 {
            scene.enter(0, &format!("number {turn}"));
            break_off(&scene, 0);
        }
        // The last one did not even begin to arrive: what is there is older.
        scene.enter(0, "the last one");
        scene.script([trouble(
            Call::WriteDatabase,
            Trouble::Fails(TargetError::NotReachable),
        )]);
        assert_eq!(scene.sync(0), [Status::NotReachable]);
        scene.enter(0, "after that");
        assert_eq!(scene.sync(0), [Status::Synced]);
        for text in ["number 0", "number 2", "the last one", "after that"] {
            assert!(scene.has_target(0, text), "{link:?}");
        }
    }
}

/// Without the master password as well: nothing has to be merged for it.
#[test]
fn half_a_file_is_replaced_while_the_database_is_locked() {
    for link in IN_PLACE {
        for is_changed in [false, true] {
            let scene = Scene::in_sync(link);
            scene.enter(0, "from device 0");
            break_off(&scene, 0);
            if is_changed {
                scene.enter(0, "once more from device 0");
            }
            assert_eq!(scene.sync_locked(0), [Some(Status::Synced)], "{link:?}");
            assert!(scene.has_target(0, "from device 0"));
            assert_eq!(scene.sync_locked(0), [None]);
        }
    }
}

/// All of a file has arrived, but the answer was lost. While the database is locked, it
/// is known by its content and not by its mark: another program can save a database
/// without drawing a new one, and that version must not be lost.
#[test]
fn a_whole_file_is_known_by_its_content() {
    for link in IN_PLACE {
        for is_other in [false, true] {
            let scene = Scene::in_sync(link);
            scene.enter(0, "from device 0");
            scene.script([
                trouble(Call::WriteDatabase, Trouble::NoAnswer),
                trouble(
                    Call::LookDatabase,
                    Trouble::Fails(TargetError::NotReachable),
                ),
            ]);
            assert_eq!(scene.sync(0), [Status::NotReachable]);
            scene.assert_script_is_over();
            assert!(scene.has_target(0, "from device 0"));
            scene.wait(3600);
            if is_other {
                let mut other = scene.file(0).unwrap().content.to_vec();
                other[HEADER + 100] ^= 1;
                overwritten(other)(&mut scene.stage.world());
            }
            scene.enter(0, "once more from device 0");
            let status = if is_other {
                Status::Locked
            } else {
                Status::Synced
            };
            assert_eq!(scene.sync_locked(0), [Some(status)], "{link:?}");
        }
    }
}

/// The user has agreed to replace a file of the older format. It is gone when half of the
/// new one has arrived, so nobody is asked again (KDBX-02a).
#[test]
fn the_half_of_a_converted_file_needs_no_further_consent() {
    for link in IN_PLACE {
        let scene = Scene::in_sync(link);
        let old = scene.file_with(1, "from device 1");
        let mark = Checksum::of(&old);
        scene.devices[0].old_files.borrow_mut().insert(mark);
        overwritten(old)(&mut scene.stage.world());
        scene.enter(0, "from device 0");
        let question = Status::Confirm(Question::Conversion);
        assert_eq!(scene.sync(0)[0], question);
        scene.script([
            trouble(Call::WriteDatabase, Trouble::Half),
            trouble(
                Call::LookDatabase,
                Trouble::Fails(TargetError::NotReachable),
            ),
        ]);
        let agreed = Agreed {
            conversion: true,
            ..NOTHING
        };
        assert_eq!(scene.sync_with(0, agreed), [Status::NotReachable]);
        scene.assert_script_is_over();
        scene.wait(3600);
        assert_eq!(scene.sync_locked(0), [Some(Status::Synced)], "{link:?}");
        assert!(scene.has_target(0, "from device 0"));
        assert!(scene.has_target(0, "from device 1"));
    }
}

/// The program ends while it sends, and notes nothing. The working copy tells that
/// the half is its own. While it is locked, nobody can say whether the working copy
/// itself is still whole.
#[test]
fn half_a_file_is_known_again_after_the_program_has_ended() {
    for link in IN_PLACE {
        let scene = Scene::in_sync(link);
        let whole = scene.file_with(0, "from device 0");
        let half = whole[..SIZE / 2].to_vec();
        overwritten(half.clone())(&mut scene.stage.world());
        scene.devices[0].restart();
        assert_eq!(scene.sync_locked(0), [Some(Status::Locked)]);
        assert_eq!(*scene.file(0).unwrap().content, half);
        assert_eq!(scene.sync(0), [Status::Synced], "{link:?}");
        assert!(scene.has_target(0, "from device 0"));
    }
}

/// Of the very first file only a part arrives.
#[test]
fn half_of_the_first_file_is_replaced() {
    for link in IN_PLACE {
        let scene = Scene::new(&[&[link], &[link]]);
        scene.enter(0, "from device 0");
        break_off(&scene, 0);
        assert_eq!(scene.sync(0), [Status::Synced], "{link:?}");
        assert_eq!(scene.sync(1), [Status::Synced], "{link:?}");
        assert!(scene.has_device(1, "from device 0"));
    }
}

/// So little has arrived that nothing in it tells where it comes from. That counts
/// only if something was sent.
#[test]
fn a_file_that_ends_in_its_header_is_replaced_only_after_sending() {
    for link in IN_PLACE {
        for size in [0, 5, 20, 40] {
            let scene = Scene::in_sync(link);
            let beginning = scene.disk(1)[..size].to_vec();
            let cut = || overwritten(beginning.clone())(&mut scene.stage.world());
            cut();
            scene.enter(0, "from device 0");
            assert!(is_unreadable(&scene.sync(0)), "{link:?} {size}");
            assert_eq!(*scene.file(0).unwrap().content, beginning);

            let scene = Scene::in_sync(link);
            scene.enter(0, "from device 0");
            break_off(&scene, 0);
            overwritten(beginning)(&mut scene.stage.world());
            assert_eq!(scene.sync(0), [Status::Synced], "{link:?} {size}");
            assert!(scene.has_target(0, "from device 0"));
        }
        // What is no beginning of a database was written by somebody else.
        let scene = Scene::in_sync(link);
        scene.enter(0, "from device 0");
        break_off(&scene, 0);
        overwritten(b"<html>".to_vec())(&mut scene.stage.world());
        assert!(is_unreadable(&scene.sync(0)));
    }
}

/// Somebody puts an older working copy back from a backup. It lacks what has arrived
/// by half, so the user has to decide.
#[test]
fn an_older_working_copy_does_not_replace_half_a_file() {
    for link in IN_PLACE {
        for is_changed in [false, true] {
            let scene = Scene::in_sync(link);
            let older = scene.disk(0);
            scene.enter(0, "after the backup");
            break_off(&scene, 0);
            let half = scene.file(0).unwrap().content;
            scene.devices[0].state.borrow_mut().disk = older;
            scene.devices[0].restart();
            if is_changed {
                scene.enter(0, "after the return");
            }
            assert_ne!(scene.sync_locked(0), [Some(Status::Synced)]);
            assert!(is_unreadable(&scene.sync(0)), "{link:?}");
            assert_eq!(scene.file(0).unwrap().content, half);
        }
    }
}

/// A server that keeps the half of a file never gets the chance to do so with the
/// database, although it would check the condition.
#[test]
fn the_database_stays_whole_at_a_server_that_keeps_halves() {
    for what in [Trouble::Half, Trouble::HalfUnnoticed] {
        let scene = Scene::in_sync(HALVING);
        scene.enter(0, "from device 0");
        scene.script([
            trouble(Call::WriteBeside, what),
            trouble(Call::WriteBeside, what),
            trouble(Call::WriteBeside, what),
        ]);
        let before = scene.file(0).unwrap().content;
        let status = scene.sync(0);
        assert!(matches!(status[..], [Status::Failed(_)]), "{status:?}");
        scene.assert_script_is_over();
        assert_eq!(scene.file(0).unwrap().content, before);
        assert!(!scene.calls().contains(&Call::WriteDatabase));
        assert_eq!(scene.sync_with(0, NOTHING), [Status::Synced]);
        assert!(scene.has_target(0, "from device 0"));
        assert!(!scene.calls().contains(&Call::WriteDatabase));
    }
}
