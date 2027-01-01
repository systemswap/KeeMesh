//! Single cases, each with a script of what goes wrong when.

mod clocks;
mod locked;
mod order;
mod partial;
mod rules;
mod targets;
mod ties;

use std::sync::Arc;

use keemesh_sync::{
    decide::Agreed,
    fingerprint::Checksum,
    procedure::{Outcome, Report},
    status::Status,
};

use crate::{
    actions::new_entry,
    connection::{Call, Link, Protocol, Scripted, Trouble},
    contents::texts,
    device::Device,
    format::{Content, Format, Shelf, settings},
    server::{Condition, DATABASE, File, Request, Server},
    stage::{START, Stage, World},
    support::rng::Rng,
};

/// Nothing that needs a permission may happen.
const NOTHING: Agreed = Agreed {
    create_again: false,
    replace_unreadable: false,
    other_clock: false,
    conversion: false,
};

const REPLACE: Agreed = Agreed {
    replace_unreadable: true,
    ..NOTHING
};

/// The usual server: conditions, and versions made of size and time.
const WEBDAV: Link = Link {
    server: 0,
    protocol: Protocol::WebDav,
    has_clock: true,
    is_ahead_by: 0,
    is_writable: true,
    overwrites_directly: false,
    writes_in_place: true,
};

/// A server with conditions that keeps the half of a file if the connection breaks.
const HALVING: Link = Link {
    writes_in_place: false,
    ..WEBDAV
};

/// A server without conditions, where a renamed file is no different from any
/// other one.
const PLAIN: Link = Link {
    protocol: Protocol::PlainWebDav,
    ..HALVING
};

/// A shared folder.
const SHARE: Link = Link {
    protocol: Protocol::Share,
    ..HALVING
};

/// A few devices and targets. No time passes but when somebody waits.
struct Scene {
    stage: Arc<Stage>,
    devices: Vec<Device>,
}

impl Scene {
    /// Devices with these ways to targets. All begin with the same content, and
    /// there is nothing at the targets.
    fn new(links: &[&[Link]]) -> Self {
        let mut rng = Rng::new(1);
        let now = keemesh_core::model::Time::from_unix(START / 1000 - 1000).unwrap();
        let mut database = keemesh_core::edit::new_database("Family", "Top", now).unwrap();
        database.root.uuid = keemesh_core::model::Uuid::from_bytes([7; 16]);
        let content = Content {
            database,
            settings: settings(),
        };
        let servers = links.iter().flat_map(|links| links.iter());
        let servers = 1 + servers.map(|link| link.server).max().unwrap();
        let servers = (0..servers).map(|_| Server {
            tick: 1000,
            ..Server::default()
        });
        let format: Arc<dyn Format> = Arc::new(Shelf::default());
        let world = World::new(rng.fork(), format, servers.collect());
        let stage = Arc::new(Stage::new(world, links.len()));
        let devices = links.iter().enumerate().map(|(number, links)| {
            Device::new(number, &stage, links.to_vec(), &content, rng.fork(), 0)
        });
        Self {
            devices: devices.collect(),
            stage,
        }
    }

    /// Two devices that are in sync, with the last write long ago.
    fn in_sync(link: Link) -> Self {
        let scene = Self::new(&[&[link], &[link]]);
        scene.enter(0, "at first");
        for device in [0, 1] {
            assert_eq!(scene.sync(device), [Status::Synced]);
        }
        scene.wait(3600);
        for device in [0, 1] {
            assert_eq!(scene.sync(device), [Status::Synced]);
        }
        scene.stage.world().calls.clear();
        scene
    }

    /// The user enters something, and it is saved.
    fn enter(&self, device: usize, text: &str) {
        new_entry(&self.devices[device], text);
        self.devices[device].save().unwrap();
    }

    fn sync(&self, device: usize) -> Vec<Status> {
        self.sync_with(device, NOTHING)
    }

    fn sync_with(&self, device: usize, agreed: Agreed) -> Vec<Status> {
        self.outcome(device, agreed)
            .targets
            .into_iter()
            .map(status)
            .collect()
    }

    fn outcome(&self, device: usize, agreed: Agreed) -> Outcome {
        let outcome = self.devices[device].sync(agreed).unwrap();
        self.assert_no_failure();
        outcome
    }

    /// `None` for a target that was not even asked.
    fn sync_locked(&self, device: usize) -> Vec<Option<Status>> {
        let reports = self.devices[device].send_while_locked(NOTHING).unwrap();
        self.assert_no_failure();
        reports.into_iter().map(|it| it.map(status)).collect()
    }

    fn assert_no_failure(&self) {
        let failure = self.stage.world().failure.clone();
        assert_eq!(failure, None, "{}", self.trace());
    }

    fn trace(&self) -> String {
        self.stage.world().trace.join("\n")
    }

    fn wait(&self, seconds: i64) {
        self.stage.world().now += 1000 * seconds;
    }

    fn script(&self, script: impl IntoIterator<Item = Scripted>) {
        self.stage.world().script.extend(script);
    }

    /// All of the script has happened.
    fn assert_script_is_over(&self) {
        let rest = self.stage.world().script.len();
        assert_eq!(rest, 0, "{}", self.trace());
    }

    /// The calls since the last time that somebody has asked for them.
    fn calls(&self) -> Vec<Call> {
        let calls = std::mem::take(&mut self.stage.world().calls);
        calls.into_iter().map(|(_, call)| call).collect()
    }

    fn count(&self, call: Call) -> usize {
        self.calls().into_iter().filter(|it| *it == call).count()
    }

    /// The working copy of a device after it has entered something, which
    /// nobody has seen yet.
    fn file_with(&self, device: usize, text: &str) -> Vec<u8> {
        self.enter(device, text);
        self.disk(device)
    }

    fn disk(&self, device: usize) -> Vec<u8> {
        self.devices[device].state.borrow().disk.clone()
    }

    fn file(&self, server: usize) -> Option<File> {
        self.stage.world().servers[server].database().cloned()
    }

    fn has_target(&self, server: usize, text: &str) -> bool {
        let file = self.file(server).expect("a file");
        let content = self.stage.world().format.read(&file.content).unwrap();
        has_text(&content, text)
    }

    fn has_device(&self, device: usize, text: &str) -> bool {
        let state = self.devices[device].state.borrow();
        let disk = self.stage.world().format.read(&state.disk).unwrap();
        has_text(&disk, text) && has_text(&state.memory, text)
    }

    /// The names of all files at a target but the database.
    fn others(&self, server: usize) -> Vec<String> {
        let world = self.stage.world();
        let names = world.servers[server].files.keys();
        names.filter(|name| *name != DATABASE).cloned().collect()
    }

    fn arrived(&self, device: usize) -> Option<Checksum> {
        self.devices[device].state.borrow().config[0].arrived
    }
}

fn status(report: Report) -> Status {
    report.status
}

fn has_text(content: &Content, text: &str) -> bool {
    texts(&content.database).iter().any(|(_, it)| it == text)
}

/// Somebody writes this file directly to the first target.
fn overwritten(file: Vec<u8>) -> impl FnOnce(&mut World) + Send {
    move |world| {
        let request = Request::Write {
            name: DATABASE.to_owned(),
            content: Arc::new(file),
            condition: Condition::Overwrite,
        };
        let (now, step) = (world.now, world.step);
        world.servers[0].carry_out(request, now, step).unwrap();
    }
}

/// Somebody deletes the file at the first target.
fn deleted(world: &mut World) {
    let (now, step) = (world.now, world.step);
    let name = DATABASE.to_owned();
    let request = Request::Delete { name };
    world.servers[0].carry_out(request, now, step).unwrap();
}

/// Somebody moves a file with this content to the first target that was written
/// earlier.
fn renamed(file: Vec<u8>, written: i64) -> impl FnOnce(&mut World) + Send {
    move |world| {
        let name = "somebody's file";
        let write = Request::Write {
            name: name.to_owned(),
            content: Arc::new(file),
            condition: Condition::Overwrite,
        };
        let rename = Request::Rename {
            from: name.to_owned(),
            to: DATABASE.to_owned(),
            replaces: true,
        };
        let (now, step) = (world.now, world.step);
        let server = &mut world.servers[0];
        server.carry_out(write, written, step).unwrap();
        server.carry_out(rename, now, step).unwrap();
    }
}

fn before(call: Call, meanwhile: impl FnOnce(&mut World) + Send + 'static) -> Scripted {
    Scripted::Before(call, Box::new(meanwhile))
}

fn trouble(call: Call, trouble: Trouble) -> Scripted {
    Scripted::Trouble(call, trouble)
}
