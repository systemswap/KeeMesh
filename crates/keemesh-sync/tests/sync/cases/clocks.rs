//! Clocks that somebody sets (SYNC-10).
//!
//! A target whose clock goes back has the same time a second time. A file from then
//! can look like the one before, and only the content tells them apart.

use keemesh_sync::{
    decide::Agreed,
    status::{Question, Status},
};

use super::{NOTHING, PLAIN, SHARE, Scene, WEBDAV, overwritten, renamed};
use crate::{
    connection::{Call, Link, Scripted},
    stage::World,
};

const TWO_HOURS: i64 = 7_200_000;

/// The user knows that the clocks differ.
const OTHER_CLOCK: Agreed = Agreed {
    other_clock: true,
    ..NOTHING
};

const DIRECTLY: Link = Link {
    overwrites_directly: true,
    ..PLAIN
};

impl Scene {
    /// Sets the clock of the first target. The number is the difference to the real
    /// time in milliseconds.
    fn set_clock(&self, offset: i64) {
        self.stage.world().servers[0].offset = offset;
    }

    /// The size and the time of the database, which make its version.
    fn looks(&self) -> (usize, i64) {
        let file = self.file(0).unwrap();
        (file.content.len(), file.modified)
    }
}

/// The clock of the server jumps ahead, a device reads, the clock jumps back, and
/// another device writes a file of the same size at what is the same time for the
/// server. Much later the clock is further than at the first look, and still the
/// attributes prove nothing.
#[test]
fn a_file_from_the_same_time_after_a_jump_and_back_is_noticed() {
    for link in [PLAIN, WEBDAV] {
        let scene = Scene::new(&[&[PLAIN], &[link], &[PLAIN]]);
        scene.enter(0, "from device 0");
        assert_eq!(scene.sync(0), [Status::Synced]);
        let first = scene.looks();

        scene.set_clock(TWO_HOURS);
        assert_eq!(scene.sync_with(1, OTHER_CLOCK), [Status::Synced]);
        scene.set_clock(0);
        scene.enter(2, "from device 2");
        assert_eq!(scene.sync(2), [Status::Synced]);
        assert_eq!(scene.looks(), first, "the files have to look the same");

        scene.wait(4 * 3600);
        assert_eq!(scene.sync(1), [Status::Synced]);
        assert!(scene.has_device(1, "from device 2"), "{}", scene.trace());
        scene.calls();
        assert_eq!(scene.sync(1), [Status::Synced]);
        assert_eq!(scene.calls(), [Call::LookDatabase]);
    }
}

/// A target that device 0 has just written, with a clock that is ahead from now on,
/// and a script: as soon as the device has loaded the file, the clock goes back, and
/// another file with the same attributes takes its place.
fn set_back_after_loading(link: Link) -> Scene {
    let scene = Scene::in_sync(link);
    let other = scene.file_with(1, "from device 1");
    scene.enter(0, "from device 0");
    assert_eq!(scene.sync(0), [Status::Synced]);
    let written = scene.looks();
    let now = scene.stage.world().now;
    let is_same_file = link == SHARE_DIRECTLY;
    if !is_same_file {
        // The version is not weak any more.
        scene.wait(5);
    }
    scene.set_clock(TWO_HOURS);
    let meanwhile = move |world: &mut World| {
        world.servers[0].offset = 0;
        if is_same_file {
            overwritten(other)(world);
        } else {
            renamed(other, now)(world);
        }
        let file = world.servers[0].database().unwrap();
        let looks = (file.content.len(), file.modified);
        assert_eq!(looks, written, "the files have to look the same");
    };
    scene.enter(0, "once more from device 0");
    scene.script([Scripted::After(Call::Load, Box::new(meanwhile))]);
    scene
}

const SHARE_DIRECTLY: Link = Link {
    overwrites_directly: true,
    ..SHARE
};

/// The same within one sync, between the loading and the request that replaces the
/// file. Neither the last look nor a version that the server checks shows it.
#[test]
fn a_clock_that_is_set_back_during_a_sync_is_noticed() {
    for link in [PLAIN, DIRECTLY, WEBDAV, SHARE_DIRECTLY] {
        let scene = set_back_after_loading(link);
        assert_eq!(scene.sync_with(0, OTHER_CLOCK), [Status::Synced]);
        scene.assert_script_is_over();
        for text in ["from device 1", "once more from device 0"] {
            assert!(scene.has_target(0, text), "{link:?}: {}", scene.trace());
            assert!(scene.has_device(0, text), "{link:?}");
        }
    }
}

/// A small step is enough if the file was new at the look that is remembered, and
/// somebody writes into the file itself.
#[test]
fn a_small_step_back_to_the_time_of_a_new_file_is_noticed() {
    for seconds in [4, 10, 29] {
        let scene = Scene::in_sync(SHARE_DIRECTLY);
        let other = scene.file_with(1, "from device 1");
        scene.enter(0, "from device 0");
        assert_eq!(scene.sync(0), [Status::Synced]);
        let written = scene.looks();
        scene.set_clock(seconds * 1000);
        assert_eq!(scene.sync(0), [Status::Synced]);
        scene.set_clock(0);
        overwritten(other)(&mut scene.stage.world());
        assert_eq!(scene.looks(), written, "the files have to look the same");

        scene.wait(3600);
        assert_eq!(scene.sync(0), [Status::Synced]);
        assert!(scene.has_device(0, "from device 1"), "{seconds}");
        assert!(scene.has_target(0, "from device 0"), "{seconds}");
    }
}

/// While the database is locked, nothing is sent over such a file: it has to be
/// merged first (SYNC-07).
#[test]
fn a_locked_database_is_not_sent_after_a_jump_and_back() {
    for link in [PLAIN, WEBDAV] {
        let scene = Scene::in_sync(link);
        let other = scene.file_with(1, "from device 1");
        scene.enter(0, "from device 0");
        assert_eq!(scene.sync(0), [Status::Synced]);
        let (written, now) = (scene.looks(), scene.stage.world().now);
        scene.set_clock(TWO_HOURS);
        assert_eq!(scene.sync_with(0, OTHER_CLOCK), [Status::Synced]);
        scene.set_clock(0);
        renamed(other, now)(&mut scene.stage.world());
        assert_eq!(scene.looks(), written, "the files have to look the same");

        scene.wait(4 * 3600);
        scene.enter(0, "once more from device 0");
        assert_eq!(scene.sync_locked(0), [Some(Status::Locked)], "{link:?}");
        assert!(scene.has_target(0, "from device 1"));
        assert_eq!(scene.sync(0), [Status::Synced]);
        for text in ["from device 1", "once more from device 0"] {
            assert!(scene.has_target(0, text), "{link:?}");
        }
    }
}

/// A clock that is set costs one more loading, whichever it is. If nothing is new,
/// nobody is asked anything. Clocks that always differ, or move apart a little, cost
/// nothing.
#[test]
fn a_clock_that_is_set_costs_one_loading() {
    let second = 1000;
    for link in [WEBDAV, PLAIN, SHARE] {
        for (step, is_noticed) in [
            (TWO_HOURS, true),
            (-1800 * second, true),
            (32 * second, true),
            (-32 * second, true),
            (28 * second, false),
            (-28 * second, false),
        ] {
            for is_device in [false, true] {
                let mut scene = Scene::in_sync(link);
                if is_device {
                    scene.devices[0].offset = step;
                } else {
                    scene.set_clock(step);
                }
                scene.wait(3600);
                for is_first in [true, false] {
                    assert_eq!(scene.sync(0), [Status::Synced], "{link:?} {step}");
                    let loads = scene.count(Call::Load);
                    let expected = usize::from(is_noticed && is_first);
                    assert_eq!(loads, expected, "{link:?} {step} {is_device}");
                    scene.wait(3600);
                }
            }
        }
    }
}

/// The attributes are the known ones and the content is not, while the clocks
/// differ. Before anything is merged, the user has to know about the clocks
/// (SYNC-24).
#[test]
fn a_file_that_only_looks_known_is_not_merged_with_a_wrong_clock() {
    for link in [WEBDAV, PLAIN, SHARE_DIRECTLY] {
        let scene = Scene::in_sync(link);
        let other = scene.file_with(1, "from device 1");
        scene.enter(0, "from device 0");
        assert_eq!(scene.sync(0), [Status::Synced]);
        overwritten(other)(&mut scene.stage.world());
        scene.set_clock(TWO_HOURS);
        for _ in 0..2 {
            let status = scene.sync(0);
            let is_question = matches!(status[..], [Status::Confirm(Question::Clocks { .. })]);
            assert!(is_question, "{link:?} {status:?}");
            assert!(!scene.has_device(0, "from device 1"));
        }
        assert_eq!(scene.sync_with(0, OTHER_CLOCK), [Status::Synced]);
        assert!(scene.has_device(0, "from device 1"));
        assert!(scene.has_target(0, "from device 0"));
    }
}

/// The settings are from an earlier version of the program, which has not noted the
/// time of the device. Nothing is proven, and after one loading everything is as
/// usual, also while the database is locked.
#[test]
fn a_fingerprint_without_the_time_of_the_device_costs_one_loading() {
    for link in [WEBDAV, PLAIN, SHARE] {
        for is_locked in [false, true] {
            let scene = Scene::in_sync(link);
            let forget = || {
                let mut state = scene.devices[0].state.borrow_mut();
                let fingerprint = state.config[0].fingerprint.as_mut().unwrap();
                assert!(fingerprint.seen_at.take().is_some());
            };
            forget();
            if is_locked {
                scene.enter(0, "from device 0");
                assert_eq!(scene.sync_locked(0), [Some(Status::Synced)]);
                assert!(scene.has_target(0, "from device 0"));
                continue;
            }
            for loads in [1, 0] {
                assert_eq!(scene.sync(0), [Status::Synced]);
                assert_eq!(scene.count(Call::Load), loads, "{link:?}");
            }
        }
    }
}
