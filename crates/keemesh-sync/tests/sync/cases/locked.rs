//! Sending changes while the database is locked (SYNC-07).

use keemesh_sync::{
    fingerprint::Checksum,
    status::{Problem, Status},
    target::TargetError,
};

use super::{HALVING, PLAIN, SHARE, Scene, WEBDAV, before, overwritten, trouble};
use crate::connection::{Call, Link, Trouble};

const ALL: [Link; 4] = [WEBDAV, HALVING, PLAIN, SHARE];

/// The changes arrive byte for byte, and are proven as usual.
#[test]
fn changes_arrive_without_the_master_password() {
    for link in ALL {
        let scene = Scene::in_sync(link);
        assert_eq!(scene.sync_locked(0), [None]);
        assert_eq!(scene.calls(), [], "nothing is pending, so nobody asks");
        scene.enter(0, "from device 0");
        scene.enter(0, "once more from device 0");
        assert_eq!(scene.sync_locked(0), [Some(Status::Synced)]);
        assert_eq!(*scene.file(0).unwrap().content, scene.disk(0));
        assert_eq!(scene.arrived(0), Some(Checksum::of(&scene.disk(0))));
        assert_eq!(scene.sync_locked(0), [None]);
    }
}

/// Another device has written, long ago or immediately before. That needs a
/// merge.
#[test]
fn a_target_with_something_new_waits_for_the_master_password() {
    for link in ALL {
        for is_late in [false, true] {
            let scene = Scene::in_sync(link);
            let other = scene.file_with(1, "from device 1");
            scene.enter(0, "from device 0");
            if is_late {
                let call = if link == WEBDAV {
                    Call::WriteDatabase
                } else {
                    Call::LookBeside
                };
                scene.script([before(call, overwritten(other))]);
            } else {
                overwritten(other)(&mut scene.stage.world());
            }
            scene.wait(60);
            assert_eq!(scene.sync_locked(0), [Some(Status::Locked)], "{link:?}");
            assert!(scene.has_target(0, "from device 1"));
            assert_eq!(scene.sync(0), [Status::Synced]);
            assert!(scene.has_target(0, "from device 0"));
            assert!(scene.has_target(0, "from device 1"));
        }
    }
}

/// Somebody puts an older working copy back while the program does not run. It
/// lacks what the target has, and must not replace it: neither at once nor after
/// further changes.
#[test]
fn an_older_working_copy_never_replaces_the_target() {
    for link in ALL {
        for is_changed in [false, true] {
            let scene = Scene::in_sync(link);
            let older = scene.disk(0);
            scene.enter(0, "after the backup");
            assert_eq!(scene.sync(0), [Status::Synced]);
            scene.wait(3600);
            assert_eq!(scene.sync(0), [Status::Synced]);

            scene.devices[0].state.borrow_mut().disk = older;
            scene.devices[0].restart();
            assert!(!scene.has_device(0, "after the backup"));
            if is_changed {
                scene.enter(0, "after the return");
                scene.enter(0, "a second one");
            }
            assert_eq!(scene.sync_locked(0), [Some(Status::Locked)]);
            assert!(scene.has_target(0, "after the backup"));

            // The merge brings everything together, and all is as before.
            assert_eq!(scene.sync(0), [Status::Synced]);
            assert!(scene.has_device(0, "after the backup"));
            scene.enter(0, "from now on");
            assert_eq!(scene.sync_locked(0), [Some(Status::Synced)]);
            assert!(scene.has_target(0, "after the backup"));
            assert!(scene.has_target(0, "from now on"));
        }
    }
}

/// The program ends between saving the file and the configuration. Nothing is
/// lost, and the change does not count as arrived.
#[test]
fn a_change_whose_note_is_missing_waits_for_the_master_password() {
    let scene = Scene::in_sync(WEBDAV);
    let device = &scene.devices[0];
    crate::actions::new_entry(device, "just before the end");
    device.ends_in.set(Some(1));
    assert_eq!(device.save(), None);
    device.restart();
    assert!(scene.has_device(0, "just before the end"));
    assert_eq!(scene.sync_locked(0), [Some(Status::Locked)]);
    assert_eq!(scene.sync(0), [Status::Synced]);
    assert!(scene.has_target(0, "just before the end"));
}

/// A service that never notes its saves makes the user unlock the database, and
/// nothing worse.
#[test]
fn forgotten_notes_never_lead_to_an_overwritten_target() {
    for link in ALL {
        let scene = Scene::in_sync(link);
        scene.devices[0].is_forgetful.set(true);
        scene.enter(0, "from device 0");
        scene.enter(1, "from device 1");
        assert_eq!(scene.sync(1), [Status::Synced]);
        scene.calls();
        assert_eq!(scene.sync_locked(0), [Some(Status::Locked)]);
        assert_eq!(scene.calls(), []);
        assert!(scene.has_target(0, "from device 1"));
        assert_eq!(scene.sync(0), [Status::Synced]);
        assert!(scene.has_target(0, "from device 0"));
        // Even without any note, what is saved after the sync has to wait.
        scene.enter(0, "later");
        assert_eq!(scene.sync_locked(0), [Some(Status::Locked)]);
    }
}

/// A save during the sync counts for what the sync has found out.
#[test]
fn a_save_during_a_sync_is_no_foreign_file() {
    let scene = Scene::in_sync(WEBDAV);
    scene.enter(0, "from device 0");
    let device = &scene.devices[0];
    // The user goes on working at every call.
    device.edits.set(1000);
    let unreachable = Trouble::Fails(TargetError::Refused);
    scene.script([trouble(Call::WriteDatabase, unreachable)]);
    let refused = Status::Failed(Problem::Target(TargetError::Refused));
    assert_eq!(scene.sync(0), [refused]);
    device.edits.set(0);
    device.save().unwrap();
    assert_eq!(scene.sync_locked(0), [Some(Status::Synced)]);
}

/// What was merged counts only once it is in the working copy on the medium.
#[test]
fn a_merge_that_could_not_be_saved_proves_nothing() {
    for link in ALL {
        let scene = Scene::in_sync(link);
        scene.enter(1, "from device 1");
        assert_eq!(scene.sync(1), [Status::Synced]);
        scene.enter(0, "from device 0");
        let device = &scene.devices[0];
        device.is_full.set(true);
        let failed = Status::Failed(Problem::WorkingCopy);
        assert_eq!(scene.sync(0), [failed]);
        // The program ends, and only the working copy is left.
        device.is_full.set(false);
        device.restart();
        assert!(!scene.has_device(0, "from device 1"));
        assert_eq!(scene.sync_locked(0), [Some(Status::Locked)]);
        assert!(scene.has_target(0, "from device 1"));
        assert_eq!(scene.sync(0), [Status::Synced]);
        assert!(scene.has_target(0, "from device 0"));
    }
}
