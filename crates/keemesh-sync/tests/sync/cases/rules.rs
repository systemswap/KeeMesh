//! The six rules of the crate, one after the other.

use keemesh_sync::{
    fingerprint::Checksum,
    status::{Problem, Status},
    target::TargetError,
};

use super::{
    HALVING, PLAIN, REPLACE, SHARE, Scene, WEBDAV, before, deleted, has_text, overwritten, renamed,
    trouble,
};
use crate::{
    connection::{Call, Link, Scripted, Trouble},
    stage::World,
};

/// Every way to write.
const ALL: [Link; 5] = [
    WEBDAV,
    HALVING,
    PLAIN,
    SHARE,
    Link {
        overwrites_directly: true,
        ..SHARE
    },
];

/// The call that puts the new file in its place.
fn last_call(link: Link) -> Call {
    match link {
        Link {
            overwrites_directly: true,
            ..
        }
        | WEBDAV => Call::WriteDatabase,
        _ => Call::Rename,
    }
}

/// Rule 1. What comes from a target is in the working copy before anything is
/// sent, together with everything that was there before.
#[test]
fn the_working_copy_has_everything_before_the_target_is_touched() {
    for link in ALL {
        let scene = Scene::in_sync(link);
        scene.enter(0, "from device 0");
        scene.enter(1, "from device 1");
        assert_eq!(scene.sync(0), [Status::Synced]);
        let call = last_call(link);
        scene.script([before(call, |world| {
            let disk = &world.holdings[1].disk;
            assert!(has_text(disk, "from device 0") && has_text(disk, "from device 1"));
        })]);
        assert_eq!(scene.sync(1), [Status::Synced]);
        scene.assert_script_is_over();
    }
}

/// Rule 1. Another program replaces the working copy during the sync.
#[test]
fn a_working_copy_that_changes_during_the_sync_is_merged_first() {
    let scene = Scene::in_sync(WEBDAV);
    let older = scene.disk(0);
    scene.enter(0, "from device 0");
    scene.enter(1, "from device 1");
    assert_eq!(scene.sync(1), [Status::Synced]);
    let device = &scene.devices[0];
    device.state.borrow_mut().disk = older;
    assert_eq!(scene.sync(0), [Status::Synced]);
    for text in ["from device 0", "from device 1"] {
        assert!(scene.has_device(0, text));
        assert!(scene.has_target(0, text));
    }
}

/// Rule 2. Another device writes immediately before the condition is checked, or
/// before the last look. That one comes before the decisive request, not after.
#[test]
fn a_version_that_was_not_merged_is_never_replaced() {
    for link in ALL {
        let scene = Scene::in_sync(link);
        let other = scene.file_with(1, "from device 1");
        scene.enter(0, "from device 0");
        scene.wait(60);
        let script: [Scripted; 1] = [match link {
            WEBDAV => before(Call::WriteDatabase, overwritten(other)),
            // The first look is the one after which the file is loaded.
            _ if link.overwrites_directly => before(Call::Load, |world| {
                let next = |world: &mut World| {
                    let is_write = |(_, call): &(usize, Call)| *call == Call::WriteDatabase;
                    assert!(!world.calls.iter().any(is_write), "no last look");
                    overwritten(other)(world);
                };
                world.script.insert(0, before(Call::LookDatabase, next));
            }),
            _ => before(Call::LookBeside, overwritten(other)),
        }];
        scene.script(script);
        assert_eq!(scene.sync(0), [Status::Synced]);
        scene.assert_script_is_over();
        for text in ["from device 0", "from device 1"] {
            assert!(scene.has_target(0, text), "{link:?}");
            assert!(scene.has_device(0, text), "{link:?}");
        }
    }
}

/// Rule 2. Half a file is no reason to write over it: it can be the only copy of
/// something.
#[test]
fn a_file_that_nobody_can_read_stays() {
    for link in ALL {
        let scene = Scene::in_sync(link);
        let damaged = scene.disk(1)[..20].to_vec();
        overwritten(damaged.clone())(&mut scene.stage.world());
        scene.enter(0, "from device 0");
        for _ in 0..3 {
            let status = scene.sync(0);
            assert!(
                matches!(status[..], [Status::Failed(Problem::Unreadable(_))]),
                "{status:?}"
            );
            scene.wait(3600);
        }
        assert_eq!(*scene.file(0).unwrap().content, damaged);

        // With the consent of the user it is moved, not deleted.
        assert_eq!(scene.sync_with(0, REPLACE), [Status::Synced]);
        assert!(scene.has_target(0, "from device 0"));
        let [name] = &scene.others(0)[..] else {
            panic!("{:?}", scene.others(0));
        };
        assert!(name.starts_with("Family (unreadable "), "{name}");
        let world = scene.stage.world();
        assert_eq!(*world.servers[0].files[name].content, damaged);
    }
}

/// Rule 2. The user has agreed to replace a damaged file, but it is not
/// damaged: only the first transfer was.
#[test]
fn a_file_that_was_damaged_on_its_way_is_not_moved() {
    let scene = Scene::in_sync(SHARE);
    scene.enter(1, "from device 1");
    assert_eq!(scene.sync(1), [Status::Synced]);
    scene.script([trouble(Call::Load, Trouble::Damaged)]);
    assert_eq!(scene.sync_with(0, REPLACE), [Status::Synced]);
    scene.assert_script_is_over();
    assert_eq!(scene.others(0), [""; 0]);
    assert!(scene.has_device(0, "from device 1"));
}

/// Rule 3. The target says that all is well, and has only half of the file.
#[test]
fn half_a_file_never_counts_as_arrived() {
    for link in [WEBDAV, ALL[4]] {
        let scene = Scene::in_sync(link);
        scene.enter(0, "from device 0");
        let always = || trouble(Call::WriteDatabase, Trouble::HalfUnnoticed);
        scene.script([always(), always(), always()]);
        let before = scene.arrived(0);
        let not_verified = Status::Failed(Problem::NotVerified);
        assert_eq!(scene.sync(0), [not_verified]);
        scene.assert_script_is_over();
        assert_eq!(scene.arrived(0), before);
        // If it happens once, the next attempt puts it right.
        scene.script([always()]);
        assert_eq!(scene.sync(0), [Status::Synced]);
        scene.assert_script_is_over();
        assert!(scene.has_target(0, "from device 0"));
    }
    // Under another name it does not even get that far.
    let scene = Scene::in_sync(PLAIN);
    scene.enter(0, "from device 0");
    scene.script([trouble(Call::WriteBeside, Trouble::HalfUnnoticed)]);
    assert_eq!(scene.sync(0), [Status::Synced]);
    assert!(scene.has_target(0, "from device 0"));
    assert_eq!(scene.others(0), [""; 0]);
}

/// Rule 3. The connection is lost before the file can be read back.
#[test]
fn what_was_not_read_back_has_not_arrived() {
    for link in ALL {
        let scene = Scene::in_sync(link);
        scene.enter(0, "from device 0");
        let before = scene.arrived(0);
        scene.script([
            Scripted::Nothing(last_call(link)),
            trouble(
                Call::LookDatabase,
                Trouble::Fails(TargetError::NotReachable),
            ),
        ]);
        assert_eq!(scene.sync(0), [Status::NotReachable]);
        assert_eq!(scene.arrived(0), before);

        // It is there, and the next sync finds out without sending it again.
        scene.calls();
        assert_eq!(scene.sync(0), [Status::Synced]);
        assert_eq!(scene.count(last_call(link)), 0);
        assert_eq!(scene.arrived(0), Some(Checksum::of(&scene.disk(0))));
    }
}

/// Rule 4. The answer to the decisive request is lost. What has really happened
/// decides, not the error.
#[test]
fn a_lost_answer_is_neither_success_nor_failure() {
    for link in ALL {
        let call = last_call(link);
        for (what, attempts) in [(Trouble::NoAnswer, 1), (Trouble::Lost, 2)] {
            let scene = Scene::in_sync(link);
            scene.enter(0, "from device 0");
            scene.script([trouble(call, what)]);
            assert_eq!(scene.sync(0), [Status::Synced], "{link:?} {what:?}");
            assert_eq!(scene.count(call), attempts, "{link:?} {what:?}");
            assert!(scene.has_target(0, "from device 0"));
            assert_eq!(scene.others(0), [""; 0]);
        }
    }
}

/// Rule 4. A renaming that is still on its way must not happen after the next
/// attempt: until then another device may have written.
#[test]
fn a_renaming_that_comes_late_finds_nothing_to_rename() {
    let scene = Scene::in_sync(SHARE);
    scene.enter(0, "from device 0");
    scene.script([trouble(Call::Rename, Trouble::Late(10_000))]);
    assert_eq!(scene.sync(0), [Status::Synced]);
    scene.enter(1, "from device 1");
    assert_eq!(scene.sync(1), [Status::Synced]);
    let file = scene.file(0).unwrap().content;
    scene.wait(60);
    scene.stage.world().let_late_requests_happen();
    assert_eq!(scene.file(0).unwrap().content, file);
}

/// Rule 4. If it cannot be called back either, nobody tries again in this sync,
/// also if the old file disappears while the device looks what has happened.
#[test]
fn nobody_goes_on_while_a_renaming_is_uncertain() {
    for disappears in [false, true] {
        let scene = Scene::in_sync(SHARE);
        scene.enter(0, "from device 0");
        scene.script([
            trouble(Call::Rename, Trouble::Late(10_000)),
            trouble(Call::Delete, Trouble::Lost),
        ]);
        if disappears {
            scene.script([Scripted::After(Call::LookDatabase, Box::new(deleted))]);
        }
        let unknown = Status::Failed(Problem::Target(TargetError::Unknown));
        assert_eq!(scene.sync(0), [unknown], "{disappears}");
        scene.assert_script_is_over();
        assert_eq!(scene.count(Call::WriteBeside), 1);
        // It happens in the end, and the next sync notices.
        scene.wait(60);
        scene.stage.world().let_late_requests_happen();
        assert_eq!(scene.sync(0), [Status::Synced]);
        assert_eq!(scene.count(Call::Rename), 0);
    }
}

/// Rule 5. Another device writes in the same second a file of the same size.
/// Nothing but the content tells them apart, whatever the clock of the first
/// device says.
#[test]
fn a_second_file_from_the_same_moment_is_noticed() {
    for link in ALL {
        for offset in [0, 200_000] {
            let mut scene = Scene::in_sync(link);
            scene.devices[0].offset = offset;
            let other = scene.file_with(1, "from device 1");
            scene.enter(0, "from device 0");
            assert_eq!(scene.sync(0), [Status::Synced]);
            // It does not know the file that it replaces, as another program
            // would.
            overwritten(other)(&mut scene.stage.world());
            scene.wait(60);
            assert_eq!(scene.sync(0), [Status::Synced]);
            assert!(scene.has_device(0, "from device 1"), "{link:?}");
            assert!(scene.has_target(0, "from device 0"), "{link:?}");
            assert!(scene.has_target(0, "from device 1"), "{link:?}");
        }
    }
}

/// Rule 5. The clock of the target is set back, and another device writes a file
/// of the same size when it shows the same time once more. The first device may
/// have taken its look before or after the clock was set.
#[test]
fn a_time_that_comes_twice_is_noticed() {
    for link in [WEBDAV, HALVING, SHARE, ALL[4]] {
        for is_look_before in [true, false] {
            let scene = Scene::in_sync(link);
            let other = scene.file_with(1, "from device 1");
            scene.enter(0, "from device 0");
            assert_eq!(scene.sync(0), [Status::Synced]);
            let set_back = || scene.stage.world().servers[0].offset -= 60_000;
            if is_look_before {
                scene.wait(60);
                assert_eq!(scene.sync(0), [Status::Synced]);
                set_back();
            } else {
                set_back();
                assert_eq!(scene.sync(0), [Status::Synced]);
                scene.wait(60);
            }
            overwritten(other)(&mut scene.stage.world());
            scene.wait(30);
            assert_eq!(scene.sync(0), [Status::Synced]);
            assert!(scene.has_device(0, "from device 1"), "{link:?}");
            assert!(scene.has_target(0, "from device 0"), "{link:?}");
        }
    }
}

/// Rule 5. Two files are written in the same second and get their place one
/// after the other. Only a target that tells the time of the last change or the
/// number of the file shows a difference.
#[test]
fn a_file_that_is_renamed_later_is_noticed() {
    for link in ALL {
        let scene = Scene::in_sync(link);
        let other = scene.file_with(1, "from device 1");
        scene.enter(0, "from device 0");
        assert_eq!(scene.sync(0), [Status::Synced]);
        let written = scene.stage.world().now;
        scene.wait(100);
        assert_eq!(scene.sync(0), [Status::Synced]);
        renamed(other, written)(&mut scene.stage.world());
        scene.wait(60);
        assert_eq!(scene.sync(0), [Status::Synced]);
        assert!(scene.has_device(0, "from device 1"), "{link:?}");
        assert!(scene.has_target(0, "from device 0"), "{link:?}");
    }
}

/// Rule 5. The same between the merge and the renaming. The attributes at the
/// last look are those of the version that was merged.
#[test]
fn the_last_look_compares_the_content_if_the_attributes_prove_nothing() {
    let scene = Scene::in_sync(PLAIN);
    let other = scene.file_with(1, "from device 1");
    scene.enter(0, "from device 0");
    assert_eq!(scene.sync(0), [Status::Synced]);
    let written = scene.stage.world().now;
    scene.wait(100);
    scene.enter(0, "once more from device 0");
    scene.script([before(Call::LookBeside, renamed(other, written))]);
    assert_eq!(scene.sync(0), [Status::Synced]);
    scene.assert_script_is_over();
    assert!(scene.has_target(0, "from device 1"));
    assert!(scene.has_target(0, "once more from device 0"));
}

/// Rule 6. Another device renames its file in the moment between the last look
/// and the renaming of this one. What it has written comes back with its next
/// sync.
#[test]
fn what_was_overwritten_unseen_comes_back() {
    let scene = Scene::in_sync(SHARE);
    let other = scene.file_with(1, "from device 1");
    scene.enter(0, "from device 0");
    scene.script([before(Call::Rename, overwritten(other))]);
    assert_eq!(scene.sync(0), [Status::Synced]);
    scene.assert_script_is_over();
    assert!(!scene.has_target(0, "from device 1"));
    assert_eq!(scene.sync(1), [Status::Synced]);
    for text in ["from device 0", "from device 1"] {
        assert!(scene.has_target(0, text));
    }
}
