//! Targets that are not as they should be.

use std::time::Duration;

use keemesh_sync::{
    decide::Agreed,
    fingerprint::Checksum,
    status::{Problem, Question, Status},
    target::TargetError,
};

use super::{NOTHING, PLAIN, REPLACE, SHARE, Scene, WEBDAV, deleted, overwritten, trouble};
use crate::connection::{Call, Link, Trouble};

/// A drive that is not connected can look like an empty folder. A new file
/// there would hide the real one, or fill the place under it (SYNC-32a).
#[test]
fn an_empty_folder_is_no_reason_to_create_the_file_again() {
    for link in [WEBDAV, PLAIN, SHARE] {
        let scene = Scene::in_sync(link);
        deleted(&mut scene.stage.world());
        scene.enter(0, "from device 0");
        scene.calls();
        for _ in 0..3 {
            assert_eq!(scene.sync(0), [Status::Missing]);
            assert_eq!(scene.sync_locked(0), [Some(Status::Missing)]);
        }
        assert!(scene.calls().iter().all(|call| *call == Call::LookDatabase));
        assert!(scene.file(0).is_none());

        let agreed = Agreed {
            create_again: true,
            ..NOTHING
        };
        assert_eq!(scene.sync_with(0, agreed), [Status::Synced]);
        assert!(scene.has_target(0, "from device 0"));
    }
}

/// At the first sync the file is created, but not in a folder that is not there.
#[test]
fn the_first_file_is_created_only_in_an_existing_folder() {
    let scene = Scene::new(&[&[SHARE]]);
    let no_folder = TargetError::NoFolder;
    scene.script([trouble(Call::LookDatabase, Trouble::Fails(no_folder))]);
    let status = Status::Failed(Problem::Target(no_folder));
    assert_eq!(scene.sync(0), [status]);
    assert!(scene.file(0).is_none());
    assert_eq!(scene.sync(0), [Status::Synced]);
    assert!(scene.file(0).is_some());
}

/// Two devices create the file at the same time. The second one merges.
#[test]
fn the_first_file_of_another_device_is_not_replaced() {
    for link in [WEBDAV, PLAIN, SHARE] {
        let scene = Scene::new(&[&[link], &[link]]);
        let other = scene.file_with(1, "from device 1");
        scene.enter(0, "from device 0");
        let call = if link == WEBDAV {
            Call::WriteDatabase
        } else {
            Call::Rename
        };
        scene.script([super::before(call, overwritten(other))]);
        assert_eq!(scene.sync(0), [Status::Synced]);
        scene.assert_script_is_over();
        for text in ["from device 0", "from device 1"] {
            assert!(scene.has_target(0, text), "{link:?}");
        }
    }
}

/// Two ways can lead to one file, for example by name and by address.
#[test]
fn two_targets_can_be_the_same_file() {
    let scene = Scene::new(&[&[WEBDAV, SHARE], &[SHARE]]);
    scene.enter(0, "from device 0");
    let synced = [Status::Synced, Status::Synced];
    assert_eq!(scene.sync(0), synced);
    scene.enter(1, "from device 1");
    assert_eq!(scene.sync(1), [Status::Synced]);
    scene.enter(0, "once more from device 0");
    assert_eq!(scene.sync(0), synced);
    assert!(scene.has_target(0, "from device 1"));
    assert!(scene.has_target(0, "once more from device 0"));
    scene.wait(3600);
    assert_eq!(scene.sync(0), synced);
    scene.calls();
    assert_eq!(scene.sync(0), synced);
    assert_eq!(scene.calls(), [Call::LookDatabase, Call::LookDatabase]);
}

/// Changes are taken from a target that cannot be written, and nobody tries to
/// write there.
#[test]
fn a_target_that_can_only_be_read_is_read() {
    let read_only = Link {
        is_writable: false,
        ..SHARE
    };
    let scene = Scene::new(&[&[read_only], &[SHARE]]);
    assert_eq!(scene.sync(0), [Status::ReadOnly]);
    scene.enter(1, "from device 1");
    assert_eq!(scene.sync(1), [Status::Synced]);
    assert_eq!(scene.sync(0), [Status::Synced]);
    assert!(scene.has_device(0, "from device 1"));
    scene.enter(0, "from device 0");
    let file = scene.file(0).unwrap().content;
    scene.calls();
    assert_eq!(scene.sync(0), [Status::ReadOnly]);
    assert_eq!(scene.calls(), [Call::LookDatabase, Call::Load]);
    assert_eq!(scene.file(0).unwrap().content, file);
}

/// A file of the older format is read, but not replaced by one of the newer
/// format until the user agrees (KDBX-02a).
#[test]
fn an_old_file_is_converted_only_with_consent() {
    let scene = Scene::in_sync(WEBDAV);
    let old = scene.file_with(1, "from device 1");
    let mark = |device: usize| {
        let device = &scene.devices[device];
        device.old_files.borrow_mut().insert(Checksum::of(&old));
    };
    mark(0);
    overwritten(old.clone())(&mut scene.stage.world());
    scene.enter(0, "from device 0");
    let question = Status::Confirm(Question::Conversion);
    for _ in 0..2 {
        assert_eq!(scene.sync(0)[0], question);
        assert!(scene.has_device(0, "from device 1"));
        // Without the key nobody can tell from the outside, so it is remembered.
        assert_eq!(scene.sync_locked(0), [Some(question.clone())]);
        assert_eq!(*scene.file(0).unwrap().content, old);
        scene.wait(3600);
    }
    let agreed = Agreed {
        conversion: true,
        ..NOTHING
    };
    assert_eq!(scene.sync_with(0, agreed), [Status::Synced]);
    assert!(scene.has_target(0, "from device 0"));
}

/// Somebody puts an older file at a target that must not be written. The working
/// copy had arrived there before, and that does not count any more: the target
/// lacks something as long as the older file is there.
#[test]
fn an_older_file_that_must_not_be_replaced_is_never_in_sync() {
    let agreed_later = [
        (false, Status::ReadOnly),
        (true, Status::Confirm(Question::Conversion)),
    ];
    for (is_conversion, expected) in agreed_later {
        let mut scene = Scene::in_sync(SHARE);
        let older = scene.disk(0);
        scene.enter(0, "from device 0");
        assert_eq!(scene.sync(0), [Status::Synced]);
        scene.wait(3600);
        assert_eq!(scene.sync(0), [Status::Synced]);

        overwritten(older.clone())(&mut scene.stage.world());
        let device = &mut scene.devices[0];
        if is_conversion {
            let mut old_files = device.old_files.borrow_mut();
            old_files.insert(Checksum::of(&older));
        } else {
            device.links[0].is_writable = false;
        }
        for _ in 0..3 {
            scene.wait(3600);
            assert_eq!(scene.sync(0)[..], *std::slice::from_ref(&expected));
            assert_eq!(scene.sync_locked(0), [Some(expected.clone())]);
            assert_ne!(scene.arrived(0), Some(Checksum::of(&scene.disk(0))));
        }
        assert_eq!(*scene.file(0).unwrap().content, older);
    }
}

/// The second login after a refused one could lock the device out (NET-24). A
/// server that offers no protection is not asked again either (NET-20), nor one
/// that is not there: every attempt would take as long as the first one.
#[test]
fn nobody_knocks_again_after_a_refused_login() {
    let failed = |error| Status::Failed(Problem::Target(error));
    for (error, status) in [
        (
            TargetError::SignInRefused,
            failed(TargetError::SignInRefused),
        ),
        (TargetError::Unprotected, failed(TargetError::Unprotected)),
        (
            TargetError::Busy(Duration::from_secs(9)),
            failed(TargetError::Busy(Duration::from_secs(9))),
        ),
        (
            TargetError::Certificate,
            Status::Confirm(Question::Certificate),
        ),
        (TargetError::NotReachable, Status::NotReachable),
    ] {
        for call in [
            Call::LookDatabase,
            Call::Load,
            Call::WriteBeside,
            Call::LookBeside,
            Call::Rename,
        ] {
            let scene = Scene::in_sync(SHARE);
            scene.enter(0, "from device 0");
            scene.script([trouble(call, Trouble::Fails(error))]);
            assert_eq!(scene.sync(0), std::slice::from_ref(&status));
            assert_eq!(scene.calls().last(), Some(&call), "{}", scene.trace());
        }
    }
}

/// Temporary files of this program go after a day, of any device. Everything
/// else stays.
#[test]
fn what_interrupted_attempts_have_left_is_removed() {
    let scene = Scene::in_sync(SHARE);
    let ours = ".Family.kdbx.keemesh-tmp-0123456789abcdef";
    let names = [
        ours,
        ".Other.kdbx.keemesh-tmp-0123456789abcdef",
        "Family (unreadable 2027-01-31 14-05-59).kdbx",
        ".Family.kdbx.keemesh-tmp-0123",
        "Other.kdbx",
    ];
    let put = |name: &str| {
        let mut world = scene.stage.world();
        let file = world.servers[0].database().unwrap().clone();
        world.servers[0].files.insert(name.to_owned(), file);
    };
    names.into_iter().for_each(put);
    scene.wait(23 * 3600 - 60);
    scene.enter(0, "from device 0");
    assert_eq!(scene.sync(0), [Status::Synced]);
    assert_eq!(scene.others(0).len(), names.len());
    scene.wait(2 * 3600);
    scene.enter(0, "once more from device 0");
    assert_eq!(scene.sync(0), [Status::Synced]);
    let mut rest = scene.others(0);
    rest.sort_unstable();
    let mut expected: Vec<&str> = names.into_iter().filter(|name| *name != ours).collect();
    expected.sort_unstable();
    assert_eq!(rest, expected);
}

/// If the answer to the request that moves a damaged file away is lost, it could
/// still happen later, and to the new file.
#[test]
fn an_uncertain_move_of_a_damaged_file_ends_the_sync() {
    let scene = Scene::in_sync(SHARE);
    let damaged = scene.disk(1)[..20].to_vec();
    overwritten(damaged)(&mut scene.stage.world());
    scene.script([trouble(Call::Rename, Trouble::Late(10_000))]);
    let unknown = Status::Failed(Problem::Target(TargetError::Unknown));
    assert_eq!(scene.sync_with(0, REPLACE), [unknown]);
    assert_eq!(scene.count(Call::WriteBeside), 0);
}
