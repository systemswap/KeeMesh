//! What two states have changed in the same second (SYNC-17a, SYNC-20). A merge takes
//! the value of the target then, so an older state of the same database must not
//! become a side of its own (SYNC-07).

use keemesh_core::model::Time;
use keemesh_sync::{status::Status, target::TargetError};

use super::{PLAIN, SHARE, Scene, WEBDAV, before, overwritten, trouble};
use crate::{
    connection::{Call, Link, Trouble},
    stage::START,
};

const SYNCED: Status = Status::Synced;

/// The same kind of target at another server.
fn second(link: Link) -> Link {
    Link { server: 1, ..link }
}

impl Scene {
    /// The user gives the database this name, always in the same second. A program
    /// that adds no second to the time of the last change leaves it like this.
    fn name(&self, device: usize, name: &str) {
        let now = Time::from_unix(START / 1000).unwrap();
        let device = &self.devices[device];
        {
            let mut state = device.state.borrow_mut();
            let meta = &mut state.memory.database.meta;
            meta.name = Some(name.into());
            meta.name_changed = now.into();
            state.revision += 1;
        }
        device.publish();
        device.save().unwrap();
    }

    fn name_at_device(&self, device: usize) -> String {
        let state = self.devices[device].state.borrow();
        let disk = self.stage.world().format.read(&state.disk).unwrap();
        assert_eq!(disk.database.meta.name, state.memory.database.meta.name);
        text(&state.memory.database)
    }

    fn name_at_target(&self, server: usize) -> String {
        let file = self.file(server).unwrap();
        let content = self.stage.world().format.read(&file.content).unwrap();
        text(&content.database)
    }
}

fn text(database: &keemesh_core::model::Database) -> String {
    database.meta.name.as_ref().unwrap().expose().to_owned()
}

/// The user changes something twice in one second, with a sync in between.
#[test]
fn a_second_change_in_one_second_is_not_taken_back() {
    for link in [WEBDAV, PLAIN, SHARE] {
        let scene = Scene::in_sync(link);
        for name in ["one", "two", "three"] {
            scene.name(0, name);
            assert_eq!(scene.sync(0), [SYNCED]);
            assert_eq!(scene.name_at_device(0), name);
            assert_eq!(scene.name_at_target(0), name);
        }
        // Somebody else merges, and takes what is there.
        assert_eq!(scene.sync(1), [SYNCED]);
        assert_eq!(scene.name_at_device(1), "three");
    }
}

/// The same if the first change has arrived, and nobody has said so: what was sent from
/// here is no other side either.
#[test]
fn a_second_change_after_a_lost_answer_is_not_taken_back() {
    let in_place = Link {
        overwrites_directly: true,
        ..SHARE
    };
    for link in [WEBDAV, in_place] {
        let scene = Scene::in_sync(link);
        scene.name(0, "one");
        scene.script([
            trouble(Call::WriteDatabase, Trouble::NoAnswer),
            trouble(
                Call::LookDatabase,
                Trouble::Fails(TargetError::NotReachable),
            ),
        ]);
        assert_eq!(scene.sync(0), [Status::NotReachable]);
        scene.assert_script_is_over();
        assert_eq!(scene.name_at_target(0), "one");
        scene.wait(3600);
        scene.name(0, "two");
        assert_eq!(scene.sync(0), [SYNCED], "{link:?}");
        assert_eq!(scene.name_at_device(0), "two", "{link:?}");
        assert_eq!(scene.name_at_target(0), "two", "{link:?}");
    }
}

/// Two targets, and another device has changed something at one of them in the same
/// second. The other target has nothing new to say.
#[test]
fn a_target_without_news_does_not_undo_those_of_another_one() {
    for link in [WEBDAV, PLAIN, SHARE] {
        for (way, server) in [(link, 0), (second(link), 1)] {
            let scene = Scene::new(&[&[link, second(link)], &[way]]);
            scene.name(0, "one");
            assert_eq!(scene.sync(0), [SYNCED, SYNCED]);
            assert_eq!(scene.sync(1), [SYNCED]);
            scene.wait(3600);
            assert_eq!(scene.sync(0), [SYNCED, SYNCED]);
            scene.name(1, "other");
            assert_eq!(scene.sync(1), [SYNCED]);
            assert_eq!(scene.name_at_target(server), "other");

            assert_eq!(scene.sync(0), [SYNCED, SYNCED]);
            assert_eq!(scene.name_at_device(0), "other");
            for server in [0, 1] {
                assert_eq!(scene.name_at_target(server), "other");
            }
            // And it stays like that.
            scene.calls();
            let disk = scene.disk(0);
            for device in [0, 1, 0] {
                assert!(scene.sync(device).iter().all(|status| *status == SYNCED));
            }
            assert_eq!(scene.disk(0), disk);
            let writes = [Call::WriteDatabase, Call::WriteBeside];
            assert!(!scene.calls().iter().any(|call| writes.contains(call)));
        }
    }
}

/// The news come from the second target while the first one is written already.
#[test]
fn news_that_come_late_stay() {
    let scene = Scene::new(&[&[WEBDAV, second(WEBDAV)], &[second(WEBDAV)]]);
    scene.name(0, "one");
    assert_eq!(scene.sync(0), [SYNCED, SYNCED]);
    assert_eq!(scene.sync(1), [SYNCED]);
    scene.wait(3600);
    scene.name(1, "other");
    let other = scene.disk(1);
    scene.enter(0, "from device 0");
    scene.script([
        crate::connection::Scripted::Nothing(Call::WriteDatabase),
        before(Call::WriteDatabase, |world| {
            world.servers.swap(0, 1);
            overwritten(other)(world);
            world.servers.swap(0, 1);
        }),
    ]);
    assert_eq!(scene.sync(0), [SYNCED, SYNCED]);
    scene.assert_script_is_over();
    assert_eq!(scene.name_at_device(0), "other");
    for server in [0, 1] {
        assert_eq!(scene.name_at_target(server), "other");
        assert!(scene.has_target(server, "from device 0"));
    }
}

/// An older working copy that somebody has put back is no newer state, although
/// nobody has changed the target. It is merged, and here the target counts.
#[test]
fn an_older_working_copy_is_a_side_of_its_own() {
    for link in [WEBDAV, PLAIN, SHARE] {
        for is_changed in [false, true] {
            let scene = Scene::in_sync(link);
            scene.name(0, "one");
            let older = scene.disk(0);
            scene.name(0, "two");
            scene.enter(0, "after the backup");
            assert_eq!(scene.sync(0), [SYNCED]);

            scene.devices[0].state.borrow_mut().disk = older;
            scene.devices[0].restart();
            if is_changed {
                scene.enter(0, "after the return");
            }
            assert_eq!(scene.sync(0), [SYNCED]);
            assert!(scene.has_device(0, "after the backup"));
            assert!(scene.has_target(0, "after the backup"));
            assert_eq!(scene.name_at_device(0), "two");
            assert_eq!(scene.name_at_target(0), "two");
        }
    }
}
