//! What two states have changed in the same second (SYNC-17a, SYNC-20, SYNC-22). A
//! merge takes the value of the target then, so an older state of the same database
//! must not become a side of its own (SYNC-07).

use keemesh_core::model::{Database, Time};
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
    /// The user gives the database and its topmost group this name, always in the
    /// same second. A program that adds no second to the time of the last change
    /// leaves it like this.
    fn name(&self, device: usize, name: &str) {
        let now = Time::from_unix(START / 1000).unwrap();
        let device = &self.devices[device];
        {
            let mut state = device.state.borrow_mut();
            let database = &mut state.memory.database;
            database.meta.name = Some(name.into());
            database.meta.name_changed = now.into();
            database.root.name = Some(name.into());
            database.root.times.as_mut().unwrap().last_modified = now.into();
            state.revision += 1;
        }
        device.publish();
        device.save().unwrap();
    }

    fn name_at_device(&self, device: usize) -> String {
        let state = self.devices[device].state.borrow();
        let disk = self.stage.world().format.read(&state.disk).unwrap();
        let name = text(&state.memory.database);
        assert_eq!(text(&disk.database), name);
        name
    }

    fn name_at_target(&self, server: usize) -> String {
        let file = self.file(server).unwrap();
        let content = self.stage.world().format.read(&file.content).unwrap();
        text(&content.database)
    }
}

/// The name of the database, which is also the one of its topmost group.
fn text(database: &Database) -> String {
    assert_eq!(database.meta.name, database.root.name);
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

/// Two targets have other values of the same second. The device that knows both
/// decides once, and everybody has the same after that.
#[test]
fn two_targets_with_other_values_become_the_same() {
    for link in [WEBDAV, PLAIN, SHARE] {
        let scene = Scene::new(&[&[link, second(link)], &[link], &[second(link)]]);
        scene.name(0, "at first");
        for device in [0, 1, 2] {
            assert!(scene.sync(device).iter().all(|status| *status == SYNCED));
        }
        scene.wait(3600);
        scene.sync(0);
        scene.name(1, "one");
        scene.name(2, "two");
        for device in [1, 2] {
            assert_eq!(scene.sync(device), [SYNCED]);
        }
        assert_eq!(
            [0, 1].map(|server| scene.name_at_target(server)),
            ["one", "two"]
        );

        assert_eq!(scene.sync(0), [SYNCED, SYNCED]);
        let name = scene.name_at_device(0);
        assert!(["one", "two"].contains(&name.as_str()));
        for device in [1, 2] {
            assert_eq!(scene.sync(device), [SYNCED]);
            assert_eq!(scene.name_at_device(device), name);
        }
        scene.calls();
        for device in [0, 1, 2] {
            assert!(scene.sync(device).iter().all(|status| *status == SYNCED));
        }
        let writes = [Call::WriteDatabase, Call::WriteBeside];
        assert!(!scene.calls().iter().any(|call| writes.contains(call)));
        for server in [0, 1] {
            assert_eq!(scene.name_at_target(server), name);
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

/// The history of the first entry gets these versions, all of one second.
fn versions_of_one_second(database: &mut Database, titles: &[&str]) {
    let entry = &mut database.root.entries[0];
    let versions = titles.iter().map(|title| {
        let mut version = entry.current.clone();
        version.set_field("Title", (*title).into(), false);
        let second = Time::from_unix(START / 1000 - 500).unwrap();
        version.times.as_mut().unwrap().last_modified = second.into();
        version
    });
    let versions = versions.collect();
    entry.history.get_or_insert_default().versions = versions;
}

/// Some programs keep one earlier version of each second. If the target lacks the
/// other one, that is no reason to write it again and again. But it has to arrive
/// once: nobody else has it until then.
#[test]
fn a_second_version_of_one_second_arrives_once() {
    for link in [WEBDAV, PLAIN, SHARE] {
        let scene = Scene::in_sync(link);
        let device = &scene.devices[0];
        let save_with_other_program = |number: u64| {
            let mut content = device.state.borrow().memory.clone();
            versions_of_one_second(&mut content.database, &["one"]);
            let mut world = scene.stage.world();
            let file = world.format.write(&content, (1 << 50) + number);
            overwritten(file)(&mut world);
        };
        {
            let mut state = device.state.borrow_mut();
            versions_of_one_second(&mut state.memory.database, &["one", "two"]);
            state.revision += 1;
        }
        device.publish();
        device.save().unwrap();
        save_with_other_program(1);
        assert!(!scene.has_target(0, "two"));
        assert_eq!(scene.sync(0), [SYNCED]);
        assert!(scene.has_target(0, "one") && scene.has_target(0, "two"));

        save_with_other_program(2);
        scene.calls();
        for _ in 0..2 {
            assert_eq!(scene.sync(0), [SYNCED]);
        }
        let writes = [Call::WriteDatabase, Call::WriteBeside];
        assert!(!scene.calls().iter().any(|call| writes.contains(call)));
        assert!(!scene.has_target(0, "two") && scene.has_device(0, "two"));

        // It goes along with the next change.
        scene.enter(0, "later");
        assert_eq!(scene.sync(0), [SYNCED]);
        assert!(scene.has_target(0, "later") && scene.has_target(0, "two"));
    }
}
