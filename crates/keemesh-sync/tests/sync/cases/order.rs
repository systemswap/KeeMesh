//! Several targets, several attempts, and the end of the work.

use keemesh_sync::{
    decide::Agreed,
    status::{Problem, Status},
    target::TargetError,
};

use super::{NOTHING, PLAIN, SHARE, Scene, WEBDAV, before, overwritten, trouble};
use crate::{
    connection::{Call, Link, Meanwhile, Scripted, Trouble},
    stage::World,
};

const SECOND: Link = Link {
    server: 1,
    ..WEBDAV
};

/// Two devices that share no target, and one that knows both (SYNC-33).
fn chain() -> Scene {
    let scene = Scene::new(&[&[WEBDAV, SECOND], &[WEBDAV], &[SECOND]]);
    for device in [0, 1, 2] {
        let statuses = scene.sync(device);
        assert!(statuses.iter().all(|it| *it == Status::Synced));
    }
    scene.wait(3600);
    scene
}

/// What is new at the second target gets to the first one in the same sync.
#[test]
fn everything_new_gets_to_every_target_in_one_sync() {
    let scene = chain();
    scene.enter(1, "from device 1");
    assert_eq!(scene.sync(1), [Status::Synced]);
    scene.enter(2, "from device 2");
    assert_eq!(scene.sync(2), [Status::Synced]);
    assert_eq!(scene.sync(0), [Status::Synced, Status::Synced]);
    for server in [0, 1] {
        assert!(scene.has_target(server, "from device 1"));
        assert!(scene.has_target(server, "from device 2"));
    }
}

/// Another device writes to the second target after the first one is done. The
/// first one gets that as well.
#[test]
fn what_comes_to_light_late_gets_to_the_targets_that_were_done() {
    let scene = chain();
    let other = scene.file_with(2, "from device 2");
    scene.enter(0, "from device 0");
    scene.script([
        Scripted::Nothing(Call::WriteDatabase),
        before(Call::WriteDatabase, |world| {
            world.servers.swap(0, 1);
            overwritten(other)(world);
            world.servers.swap(0, 1);
        }),
    ]);
    assert_eq!(scene.sync(0), [Status::Synced, Status::Synced]);
    scene.assert_script_is_over();
    for server in [0, 1] {
        assert!(scene.has_target(server, "from device 0"));
        assert!(scene.has_target(server, "from device 2"));
    }
}

/// An error at one target does not stop the others (SYNC-29).
#[test]
fn a_target_that_fails_does_not_stop_the_others() {
    let scene = chain();
    scene.enter(2, "from device 2");
    assert_eq!(scene.sync(2), [Status::Synced]);
    scene.enter(0, "from device 0");
    let unreachable = Trouble::Fails(TargetError::NotReachable);
    scene.script([trouble(Call::LookDatabase, unreachable)]);
    let outcome = scene.outcome(0, NOTHING);
    let [first, second] = &outcome.targets[..] else {
        panic!("{outcome:?}");
    };
    assert_eq!(first.status, Status::NotReachable);
    assert!(!first.has_written);
    assert_eq!(second.status, Status::Synced);
    assert!(second.has_written);
    assert!(scene.has_target(1, "from device 0"));
    // The new entry and the group in which it is.
    assert!(!outcome.summary.changes.objects.is_empty());
    assert_eq!(scene.sync(0), [Status::Synced, Status::Synced]);
    assert!(scene.has_target(0, "from device 2"));
}

/// After three attempts it is enough (SYNC-29).
#[test]
fn a_file_is_sent_three_times_at_most() {
    for (link, call) in [
        (WEBDAV, Call::WriteDatabase),
        (PLAIN, Call::WriteBeside),
        (SHARE, Call::Rename),
    ] {
        let scene = Scene::in_sync(link);
        scene.enter(0, "from device 0");
        scene.script((0..9).map(|_| trouble(call, Trouble::Lost)));
        let unknown = Status::Failed(Problem::Target(TargetError::Unknown));
        assert_eq!(scene.sync(0), [unknown]);
        assert_eq!(scene.count(call), 3);
        assert_eq!(scene.others(0), [""; 0]);
        // Nothing is forgotten.
        scene.stage.world().script.clear();
        assert_eq!(scene.sync(0), [Status::Synced]);
        assert!(scene.has_target(0, "from device 0"));
    }
}

/// Another device that is always faster does not keep this one busy for ever.
/// Everything that it writes is taken all the same.
#[test]
fn two_devices_do_not_keep_each_other_busy() {
    let scene = Scene::in_sync(WEBDAV);
    scene.enter(0, "from device 0");
    let texts: Vec<String> = (0..9).map(|number| format!("change {number}")).collect();
    let files: Vec<_> = texts.iter().map(|text| scene.file_with(1, text)).collect();
    for file in files {
        scene.script([
            before(Call::WriteDatabase, overwritten(file)),
            Scripted::Nothing(Call::WriteDatabase),
        ]);
    }
    let status = Status::Failed(Problem::TooManyChanges);
    assert_eq!(scene.sync(0), [status]);
    assert_eq!(scene.count(Call::WriteDatabase), 6);
    assert!(scene.has_device(0, "change 4"));
    assert!(!scene.has_device(0, "change 5"));
    scene.stage.world().script.clear();
    assert_eq!(scene.sync(0), [Status::Synced]);
    assert!(scene.has_target(0, "from device 0"));
}

/// The device sleeps between writing its file and renaming it. Others rely on it
/// that such a file does not appear much later.
#[test]
fn a_file_that_has_waited_too_long_is_written_again() {
    for (seconds, naps, uploads, status) in [
        (299, 1, 1, Status::Synced),
        (301, 1, 2, Status::Synced),
        (301, 2, 2, Status::Pending),
        (100_000, 2, 2, Status::Pending),
    ] {
        for when in [
            Scripted::After as fn(Call, Meanwhile) -> Scripted,
            |_, sleeps| Scripted::After(Call::LookBeside, sleeps),
        ] {
            let scene = Scene::in_sync(PLAIN);
            scene.enter(0, "from device 0");
            for _ in 0..naps {
                let sleeps = move |world: &mut World| world.now += seconds * 1000;
                scene.script([
                    when(Call::WriteBeside, Box::new(sleeps)),
                    // The last look.
                    Scripted::Nothing(Call::LookDatabase),
                ]);
            }
            assert_eq!(scene.sync(0)[0], status, "{seconds} {naps}");
            scene.assert_script_is_over();
            let count = scene.count(Call::WriteBeside);
            assert_eq!(count, uploads, "{seconds} {naps}");
            assert_eq!(scene.others(0), [""; 0]);
            assert_eq!(
                scene.has_target(0, "from device 0"),
                status == Status::Synced
            );
            assert_eq!(scene.sync(0), [Status::Synced]);
            assert!(scene.has_target(0, "from device 0"));
        }
    }
}

/// The same at a target that does not tell its time. Nobody knows there how old the
/// file is, and another device may learn it in another way. So the time counts from
/// the start of the attempt.
#[test]
fn a_file_of_unknown_age_is_not_taken_for_a_new_one() {
    for link in [PLAIN, SHARE] {
        let link = Link {
            has_clock: false,
            ..link
        };
        for (seconds, naps, uploads, status) in [
            (290, 1, 1, Status::Synced),
            (301, 1, 2, Status::Synced),
            (301, 2, 2, Status::Pending),
        ] {
            let scene = Scene::in_sync(link);
            scene.enter(0, "from device 0");
            for _ in 0..naps {
                let sleeps = move |world: &mut World| world.now += seconds * 1000;
                scene.script([
                    Scripted::After(Call::WriteBeside, Box::new(sleeps)),
                    Scripted::Nothing(Call::LookBeside),
                ]);
            }
            assert_eq!(scene.sync(0)[0], status, "{link:?} {seconds}");
            scene.assert_script_is_over();
            assert_eq!(scene.count(Call::WriteBeside), uploads, "{seconds}");
            assert_eq!(scene.others(0), [""; 0]);
            assert_eq!(scene.sync(0), [Status::Synced]);
            assert!(scene.has_target(0, "from device 0"));
        }
    }
}

/// The files of a server have the time of another computer than its answers. A
/// file that was just sent is not old because of that.
#[test]
fn a_server_with_two_clocks_gets_its_file() {
    let link = Link {
        is_ahead_by: 3_600_000,
        ..PLAIN
    };
    let agreed = Agreed {
        other_clock: true,
        ..NOTHING
    };
    let scene = Scene::new(&[&[link]]);
    for text in ["at first", "from device 0"] {
        scene.enter(0, text);
        assert_eq!(scene.sync_with(0, agreed), [Status::Synced]);
        assert_eq!(scene.count(Call::WriteBeside), 1);
        assert!(scene.has_target(0, text));
    }
}

/// A clock that is behind, or none at all, makes the procedure wait a little longer
/// and load a file once more. It never waits for ever, and it takes nothing for a
/// proof that is none (SYNC-10).
#[test]
fn a_clock_that_is_behind_costs_a_few_seconds() {
    let agreed = Agreed {
        other_clock: true,
        ..NOTHING
    };
    for link in [WEBDAV, PLAIN, SHARE] {
        for clock in [
            Some(0),
            Some(-16),
            Some(-400),
            Some(-1000),
            Some(-20_000),
            Some(-3_600_000),
            None,
        ] {
            let link = Link {
                has_clock: clock.is_some(),
                is_ahead_by: clock.unwrap_or_default(),
                ..link
            };
            let scene = Scene::new(&[&[link], &[link]]);
            assert_eq!(scene.sync_with(0, agreed), [Status::Synced]);
            for (device, text) in [(0, "one"), (1, "two"), (0, "three")] {
                scene.enter(device, text);
                let start = scene.stage.world().now;
                assert_eq!(scene.sync_with(device, agreed), [Status::Synced]);
                let waited = scene.stage.world().now - start;
                assert!(waited < 3100, "{clock:?} {waited}");
                assert!(scene.has_target(0, text));
            }
            assert_eq!(scene.sync_with(1, agreed), [Status::Synced]);
            for text in ["one", "two", "three"] {
                assert!(scene.has_device(0, text) && scene.has_device(1, text));
            }
        }
    }
}

/// The user cancels in the middle. The target is as before, or it has the whole
/// new file, and the next sync finds out.
#[test]
fn a_cancelled_sync_leaves_nothing_half_done() {
    for link in [WEBDAV, PLAIN, SHARE] {
        for calls in 0..12 {
            let scene = Scene::in_sync(link);
            scene.enter(0, "from device 0");
            let before = scene.file(0).unwrap().content;
            scene.devices[0].cancel_after.set(Some(calls));
            let statuses = scene.sync(0);
            let file = scene.file(0).unwrap().content;
            let is_new = *file == scene.disk(0);
            assert!(file == before || is_new);
            match &statuses[..] {
                [Status::Cancelled] => {}
                [Status::Synced] => assert!(is_new),
                other => panic!("{other:?}"),
            }
            scene.devices[0].cancel_after.set(None);
            assert_eq!(scene.sync(0), [Status::Synced]);
            assert!(scene.has_target(0, "from device 0"));
        }
    }
}

/// If nothing has changed, one look per target is enough, and nobody opens or
/// saves anything (SYNC-10, SYNC-12).
#[test]
fn nothing_new_costs_one_look() {
    for link in [WEBDAV, PLAIN, SHARE] {
        let scene = Scene::in_sync(link);
        let disk = scene.disk(0);
        for _ in 0..3 {
            assert_eq!(scene.sync(0), [Status::Synced]);
            assert_eq!(scene.calls(), [Call::LookDatabase]);
        }
        assert_eq!(scene.disk(0), disk);
    }
}
