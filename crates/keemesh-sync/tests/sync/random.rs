//! Random plays: devices change, sync, fail and break, and in the end nothing
//! is missing (TEST-22).

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Arc,
};

use keemesh_core::{edit::set_history_limits, merge::repair, model::Time};
use keemesh_sync::{decide::Agreed, status::Status};

use crate::{
    actions::{EVERYTHING, new_group, same_for_all, text},
    connection::{Link, Protocol, Rates},
    contents::texts,
    device::Device,
    format::{Content, Format, Kdbx, Shelf, lacks, needs_nothing, settings},
    other_program::OtherProgram,
    server::{Condition, DATABASE, Request, Server},
    stage::{START, Stage, World},
    support::{
        plays::{Ended, play_all, seeds},
        rng::Rng,
    },
};

/// What kind of play a seed gives.
struct Play {
    stage: Arc<Stage>,
    devices: Vec<Device>,
    is_strict: bool,
    /// Whether everybody writes at the same time to targets that tell nothing
    /// of renaming, and often falls asleep.
    is_crowded: bool,
}

fn first_content(rng: &mut Rng) -> Content {
    let now = Time::from_unix(START / 1000 - 1000).unwrap();
    let mut database = keemesh_core::edit::new_database("Family", "Top", now).unwrap();
    database.root.uuid = keemesh_core::model::Uuid::from_bytes([7; 16]);
    let root = database.root.uuid;
    let limit = (rng.below(10) == 0).then(|| 2 + u64::try_from(rng.below(4)).unwrap());
    set_history_limits(&mut database, limit, None, now);
    new_group(&mut database, root, rng, now);
    assert_eq!(repair(&mut database), Ok(Vec::new()));
    Content {
        database,
        settings: settings(),
    }
}

impl Play {
    fn new(seed: u64, format: Arc<dyn Format>) -> Self {
        let mut rng = Rng::new(seed);
        let is_strict = rng.below(3) == 0;
        let is_crowded = !is_strict && rng.below(4) == 0;
        let device_count = 2 + rng.below(2);
        let server_count = 1 + rng.below(2);
        let content = first_content(&mut rng);

        let mut servers: Vec<Server> = (0..server_count)
            .map(|_| Server {
                tick: rng.one_of(&[1, 1000, 2000]),
                offset: rng.one_of(&[0, 0, 1500, -40_000, 120_000]),
                is_strict,
                ..Server::default()
            })
            .collect();
        for (number, server) in servers.iter_mut().enumerate() {
            if rng.below(3) > 0 {
                let number = (1 << 60) + u64::try_from(number).unwrap();
                let request = Request::Write {
                    name: DATABASE.to_owned(),
                    content: Arc::new(format.write(&content, number)),
                    condition: Condition::IfMissing,
                };
                server.carry_out(request, START - 100_000, 0).unwrap();
            }
        }
        let link = |rng: &mut Rng, server: usize| Link {
            server,
            protocol: if is_strict {
                Protocol::WebDav
            } else if is_crowded {
                Protocol::PlainWebDav
            } else {
                rng.one_of(&[
                    Protocol::WebDav,
                    Protocol::PlainWebDav,
                    Protocol::Share,
                    Protocol::Share,
                ])
            },
            has_clock: is_crowded || rng.below(8) > 0,
            // What a server says about its time can be older than its answer.
            is_ahead_by: rng.one_of(&[0, 0, 0, -16, -400, -3000, -20_000]),
            is_writable: true,
            overwrites_directly: !is_strict && rng.below(6) == 0,
            // The servers that are not strict can keep the half of a file.
            writes_in_place: is_strict || rng.below(2) == 0,
        };
        // The first device reaches all targets, so there is always a way from
        // one device to another one.
        let links: Vec<Vec<Link>> = (0..device_count)
            .map(|device| {
                let all: Vec<usize> = if device == 0 || rng.below(2) == 0 {
                    (0..server_count).collect()
                } else {
                    vec![rng.below(server_count)]
                };
                let mut links: Vec<Link> = all.iter().map(|it| link(&mut rng, *it)).collect();
                // The same file in two ways.
                if rng.below(8) == 0 {
                    links.push(link(&mut rng, all[0]));
                }
                links
            })
            .collect();

        let wildness = rng.one_of(&[0, 5, 20, 60]);
        // At a strict target everything stays that was there once.
        let has_other_program = !is_strict && rng.below(3) == 0;
        let mut world = World::new(rng.fork(), format, servers);
        world.other_program = has_other_program.then(|| OtherProgram {
            server: rng.below(server_count),
            content: content.clone(),
            file: 1 << 59,
        });
        world.pace = if is_crowded { 30 } else { 300 };
        world.rates = Rates {
            fails: wildness,
            no_answer: wildness,
            lost: wildness,
            late: wildness,
            damaged: wildness / 2,
            half: wildness,
            lies: wildness / 2,
        };
        let stage = Arc::new(Stage::new(world, device_count));
        let devices = links.into_iter().enumerate().map(|(number, links)| {
            let offset = match rng.below(12) {
                0 => 600_000,
                1..6 => rng.milliseconds(240_000) - 120_000,
                _ => 0,
            };
            let device = Device::new(number, &stage, links, &content, rng.fork(), offset);
            device.is_forgetful.set(rng.below(8) == 0);
            device
        });
        Self {
            devices: devices.collect(),
            stage,
            is_strict,
            is_crowded,
        }
    }

    /// Every device does what it likes, all at the same time.
    fn run(&mut self) {
        let stage = &self.stage;
        let (is_strict, is_crowded) = (self.is_strict, self.is_crowded);
        stage.begin();
        std::thread::scope(|scope| {
            for device in &mut self.devices {
                scope.spawn(move || {
                    let result =
                        catch_unwind(AssertUnwindSafe(|| live(device, is_strict, is_crowded)));
                    let problem = result.err().map(|panic| {
                        let text = panic.downcast_ref::<String>().cloned();
                        text.unwrap_or_else(|| "a panic".to_owned())
                    });
                    stage.leave(device.number, problem);
                });
            }
        });
        stage.end();
    }

    /// Nothing goes wrong any more, and nobody changes anything. After some
    /// syncs all have the same, and nobody writes.
    fn come_to_rest(&self) -> Result<(), String> {
        {
            let mut world = self.stage.world();
            if let Some(failure) = world.failure.take() {
                return Err(failure);
            }
            world.rates = Rates::default();
            world.pace = 0;
            world.note(|| "everything works from now on".to_owned());
            world.is_renaming.fill(false);
            world.now += 1000 * world.rng.one_of(&[1, 10, 100, 1000, 10_000]);
            let now = world.now;
            let late = world.servers.iter_mut().flat_map(|it| &mut it.late);
            late.for_each(|late| late.due = late.due.min(now));
            world.let_late_requests_happen();
        }
        for device in &self.devices {
            device.edits.set(0);
            device.naps.set(0);
            device.is_full.set(false);
            device.is_read_only.set(false);
            device.ends_in.set(None);
            if device.has_ended.get() {
                device.restart();
            }
            device.save().ok_or("a device does not save")?;
        }
        let writes = || -> u64 {
            let world = self.stage.world();
            world.servers.iter().map(|server| server.writes).sum()
        };
        let mut rounds = 0;
        loop {
            self.stage.world().sync_other_program();
            let before = writes();
            for device in &self.devices {
                let outcome = device.sync(EVERYTHING).ok_or_else(|| self.failure())?;
                for report in outcome.targets {
                    if report.status != Status::Synced {
                        return Err(format!("in the end: {:?}", report.status));
                    }
                }
            }
            if writes() == before {
                break;
            }
            rounds += 1;
            if rounds > 8 {
                return Err("the devices do not come to rest".to_owned());
            }
        }
        self.check_contents()?;

        // The targets prove by their attributes that nothing is new, and nobody
        // loads or writes anything. If the clock of one was set back, its files
        // come from the future at first.
        self.stage.world().now += 100_000_000;
        let loads = || -> u64 {
            let world = self.stage.world();
            world.servers.iter().map(|server| server.loads).sum()
        };
        for is_last in [false, true] {
            let before = (writes(), loads());
            for device in &self.devices {
                device.sync(EVERYTHING).ok_or_else(|| self.failure())?;
            }
            let has_clocks = self.devices.iter().flat_map(|device| &device.links);
            let has_clocks = has_clocks.into_iter().all(|link| link.has_clock);
            if writes() != before.0 {
                return Err("somebody writes without a reason".to_owned());
            }
            if is_last && has_clocks && loads() != before.1 {
                return Err("somebody loads without a reason".to_owned());
            }
        }
        Ok(())
    }

    fn failure(&self) -> String {
        let failure = self.stage.world().failure.clone();
        failure.unwrap_or_else(|| "the play has ended".to_owned())
    }

    fn check_contents(&self) -> Result<(), String> {
        let world = self.stage.world();
        let first = self.devices[0].state.borrow().memory.clone();
        let mut missing = world.ledger.missing_in(&first.database);
        if world.other_program.is_some() {
            // What it leaves out can stay on the device that has it.
            for device in &self.devices[1..] {
                let found = texts(&device.state.borrow().memory.database);
                missing.retain(|entered| !found.contains(&(entered.entry, entered.text.clone())));
            }
        }
        if !missing.is_empty() && !world.is_ledger_void {
            return Err(format!("missing: {missing:?}"));
        }
        let named = |content: &Content| {
            let meta = &content.database.meta;
            (meta.name.clone(), meta.colour.clone())
        };
        let is_same = |other: &Content| {
            needs_nothing(&first, other)
                && needs_nothing(other, &first)
                && named(&first) == named(other)
        };
        for device in &self.devices[1..] {
            let other = device.state.borrow();
            if !is_same(&other.memory) {
                let lacks = [lacks(&first, &other.memory), lacks(&other.memory, &first)];
                return Err(format!(
                    "device {} has something else ({lacks:?})",
                    device.number
                ));
            }
        }
        let used = self.devices.iter().flat_map(|device| &device.links);
        for link in used {
            let file = world.servers[link.server].database().ok_or("no file")?;
            let content = world.format.read(&file.content);
            let content = content.map_err(|error| format!("target: {error}"))?;
            if !is_same(&content) {
                return Err(format!("target {} has something else", link.server));
            }
        }
        Ok(())
    }
}

/// What happens at one device.
fn live(device: &Device, is_strict: bool, is_crowded: bool) {
    let mut rng = device.rng.borrow_mut().fork();
    for _ in 0..4 + rng.below(8) {
        // An accident can happen everywhere, also while saving.
        if rng.below(6) == 0 {
            let steps = u32::try_from(rng.below(40)).unwrap();
            device.ends_in.set(Some(steps));
        }
        device.edits.set(rng.one_of(&[0, 0, 30, 100]));
        let naps = if is_crowded { 60 } else { 30 };
        device.naps.set(rng.one_of(&[0, 0, 0, naps]));
        device.is_full.set(rng.below(12) == 0);
        // A missing permission stays for a while.
        if rng.below(4) == 0 {
            device.is_read_only.set(rng.below(4) == 0);
        }
        let agreed = Agreed {
            create_again: rng.below(2) == 0,
            replace_unreadable: rng.below(2) == 0,
            other_clock: rng.below(2) == 0,
            conversion: true,
        };
        let action = if is_crowded {
            // Changes and syncs, again and again, and sometimes a long break or
            // another clock.
            rng.one_of(&[0, 0, 12, 12, 12, 12, 12, 26, 38, 39])
        } else {
            rng.below(48)
        };
        match action {
            0..11 => {
                device.edit();
                device.publish();
                if rng.below(4) > 0 {
                    let _ = device.save();
                }
            }
            11 => {
                // The program ends between the file and the configuration.
                device.edit();
                device.publish();
                device.ends_in.set(Some(1));
                let _ = device.save();
            }
            12..26 => drop(device.sync(agreed)),
            26..30 => {
                device.restart();
                drop(device.send_while_locked(agreed));
            }
            30..32 => device.restart(),
            32 => device.put_back_older_copy(true),
            33 if is_strict || rng.below(4) == 0 => {
                device.ends_in.set(None);
                device.put_back_older_copy(false);
                device.restart();
                if rng.below(2) == 0 {
                    device.edit();
                    device.publish();
                    let _ = device.save();
                    device.restart();
                }
                drop(device.send_while_locked(agreed));
            }
            34 => device.put_back_older_config(),
            35 if !is_strict => device.meddle(),
            36..38 if is_strict => device.be_replaced(),
            38 => device.set_clock_of_target(),
            44..48 => {
                let now = same_for_all(device.time());
                let _ = device.step(|world| {
                    let name = (rng.below(2) == 0).then(|| text(&mut rng));
                    if let (Some(name), Some(other)) = (name, &mut world.other_program) {
                        other.rename(&name, now);
                    }
                    world.sync_other_program();
                });
            }
            39..41 => {
                let _ = device.step(|world| world.wait_long(rng.milliseconds(1_200_000)));
            }
            _ => {
                let _ = device.step(|world| world.wait_long(rng.milliseconds(20_000)));
            }
        }
        if device.has_ended.get() {
            device.restart();
            if device.has_ended.get() {
                // Something has gone wrong elsewhere.
                return;
            }
        }
        device.ends_in.set(None);
    }
}

fn play(seed: u64, format: Arc<dyn Format>) -> Ended {
    play_with(Play::new(seed, format))
}

fn play_with(mut play: Play) -> Ended {
    play.run();
    let result = catch_unwind(AssertUnwindSafe(|| play.come_to_rest()));
    let result = result.unwrap_or_else(|_| Err("a panic at the end".to_owned()));
    let trace = std::mem::take(&mut play.stage.world().trace);
    Ended { trace, result }
}

/// Usually a few hundred plays. The variable chooses more, and
/// `KEEMESH_FIRST_SEED` others.
#[test]
fn nothing_gets_lost() {
    let seeds = seeds("KEEMESH_SEEDS", 300);
    play_all(seeds, |seed| play(seed, Arc::new(Shelf::default())));
}

/// The same with real files.
#[test]
fn nothing_gets_lost_with_real_files() {
    let seeds = seeds("KEEMESH_REAL_SEEDS", 12);
    play_all(seeds, |seed| play(seed, Arc::new(Kdbx)));
}

/// The same through real connections: every request to a server with WebDAV goes
/// through the network of this computer, and what happens there decides about
/// the play. The test server is made for this. How real servers behave is not
/// shown here.
#[test]
fn nothing_gets_lost_over_http() {
    let seeds = seeds("KEEMESH_HTTP_SEEDS", 30);
    play_all(seeds, |seed| {
        let play = Play::new(seed, Arc::new(Shelf::default()));
        play.devices.iter().for_each(|it| it.uses_http.set(true));
        play_with(play)
    });
}
