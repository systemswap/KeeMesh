//! A family over many rounds: everything that somebody can do with a database, on two
//! to four devices with one or two places, with faults of every kind in between.

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Mutex},
};

use keemesh_core::{
    edit::{self, GroupProperties},
    model::{Database, Group, Time, Uuid},
};
use keemesh_sync::status::{Problem, Status};

use crate::{
    acts::{Dice, QUIET, Rules, act},
    book::{Content, settings},
    device::{Device, EVERYTHING, NOTHING},
    faults::{Fault, Then, wrongs},
    findings::{Counts, Findings, changes, pass, put, seeds, share_out},
    place::{KINDS, Kind, Place, World},
    truth::{State, Truth},
};

fn start(dice: &mut Dice) -> Vec<u8> {
    let root = Group::with_uuid(Uuid::from_bytes([9; 16]));
    let mut database = Database::new(root);
    let now = Time::from_unix(1_790_000_000).unwrap();
    database.meta.recycle_bin_enabled = true.into();
    for number in 0..dice.below(4) {
        let properties = GroupProperties {
            name: format!("group {number}").into(),
            ..GroupProperties::default()
        };
        let top = database.root.uuid;
        edit::add_group(&mut database, top, &properties, now).unwrap();
    }
    edit::set_history_limits(&mut database, None, None, now);
    let content = Content {
        database,
        settings: settings(),
    };
    content.to_file()
}

/// What a family has done, and what has come of it.
struct Play {
    world: Arc<Mutex<World>>,
    devices: Vec<Device>,
    truth: Truth,
    found: Vec<String>,
    counts: Counts,
}

fn note_first(truth: &mut Truth, file: &[u8]) {
    let root = Group::with_uuid(Uuid::from_bytes([9; 16]));
    let content = Content::from_file(file).unwrap();
    truth.note(&Database::new(root), &content.database, None, 0);
}

fn play(seed: u64, rules: Rules) -> Play {
    let mut dice = Dice::new(seed);
    let kind = |dice: &mut Dice| dice.one_of(&KINDS).unwrap();
    let count = 2 + dice.below(3);
    let places: Vec<Kind> = (0..1 + dice.below(2)).map(|_| kind(&mut dice)).collect();
    let all: Vec<usize> = (0..places.len()).collect();
    let world = World::new(places.iter().copied().map(Place::new).collect());
    let file = start(&mut dice);
    let mut truth = Truth::default();
    note_first(&mut truth, &file);
    let mut devices: Vec<_> = (0..count)
        .map(|number| {
            // Somebody is at every place, and the first one is everywhere.
            let own = if number == 0 || dice.once_in(2) {
                all.clone()
            } else {
                vec![number % all.len()]
            };
            Device::new(number, &world, own, &file)
        })
        .collect();
    let mut old: Vec<(usize, Vec<u8>)> = Vec::new();
    let mut counts = Counts::new();
    let mut found = Vec::new();
    for place in &all {
        put(&world, *place, file.clone());
    }
    let wrongs = wrongs();
    for number in 0..25 {
        if !rules.has_right_clocks && dice.once_in(4) {
            let clock = [0, 2_000, -2_000, 100_000, -250_000, 5_000_000, -40_000_000];
            let device = dice.below(count);
            devices[device].offset = dice.one_of(&clock).unwrap();
        }
        let device = &mut devices[dice.below(count)];
        for step in 0..dice.below(4) {
            pass(&world, 4_000);
            let before = device.memory.database.clone();
            let mut done = None;
            let now = world.lock().unwrap().now;
            device.edit_if(|content, time| {
                done = act(&mut dice, content, time, number * 10 + step, rules);
                done.is_some()
            });
            if let Some((name, entry)) = done {
                *counts.entry(name.to_owned()).or_insert(0) += 1;
                truth.has_limits |= name == "history limits";
                truth.note(&before, &device.memory.database, entry, now);
                trace(&world, device, name, &before);
            }
        }
        pass(&world, 10_000 * i64::try_from(1 + dice.below(40)).unwrap());
        if rules.has_old_files && dice.once_in(6) {
            let place = dice.below(all.len());
            let content = world.lock().unwrap().places[place]
                .database()
                .map(|it| it.content.to_vec());
            old.extend(content.map(|content| (place, content)));
        }
        if rules.has_old_files && dice.once_in(12) && !old.is_empty() {
            let (place, content) = dice.one_of(&old).unwrap();
            put(&world, place, content);
            *counts
                .entry("an old file at a place".to_owned())
                .or_insert(0) += 1;
        }
        if dice.once_in(3) {
            continue;
        }
        let fault = (rules.has_faults && dice.once_in(2)).then(|| Fault {
            at: dice.below(14),
            wrong: dice.one_of(&wrongs).unwrap(),
            then: then(&mut dice),
        });
        let before = device.memory.database.clone();
        let end = if dice.once_in(6) {
            device.sync_locked()
        } else {
            device.sync_with(NOTHING, fault)
        };
        trace(&world, device, "has now", &before);
        if let Some(fault) = fault.filter(|_| end.has_failed) {
            let wrong = format!("{:?}", fault.wrong);
            let wrong = wrong.split('(').next().unwrap();
            *counts.entry(format!("fault {wrong}")).or_insert(0) += 1;
        }
        for status in end.status.iter().flatten() {
            answer(device, status, &mut found, fault);
        }
    }
    Play {
        world,
        devices,
        truth,
        found,
        counts,
    }
}

/// Notes what has become different in the database of a device.
fn trace(world: &Mutex<World>, device: &Device, what: &str, before: &Database) {
    let differences = State::of(before).differences(&State::of(&device.memory.database));
    let mut world = world.lock().unwrap();
    let line = format!("device {} at {}: {what}", device.number, world.now);
    world.trace.push(line);
    world
        .trace
        .extend(differences.into_iter().map(|it| format!("  * {it}")));
}

/// The user says yes to everything, and it is noted that there was a question.
fn answer(device: &mut Device, status: &Status, found: &mut Vec<String>, fault: Option<Fault>) {
    let question = match status {
        Status::Missing => "MISSING",
        Status::Failed(Problem::Unreadable(_)) => "UNREADABLE",
        Status::Failed(Problem::OtherDatabase | Problem::Database(_)) => "OTHER",
        Status::Confirm(_) => "CONFIRM",
        _ => return,
    };
    let wrong = fault.map(|fault| fault.wrong);
    found.push(format!("question {question} after {wrong:?}"));
    device.sync_with(EVERYTHING, None);
}

/// Everybody syncs until nothing happens any more. Returns the number of rounds in
/// which a place was written.
fn come_to_rest(play: &mut Play) -> Option<usize> {
    play.world.lock().unwrap().deliver();
    for round in 0..12 {
        pass(&play.world, 90_000_000);
        let before = changes(&play.world);
        let mut is_synced = true;
        for device in &mut play.devices {
            device.offset = 0;
            let before = device.memory.database.clone();
            let end = device.sync();
            trace(&play.world, device, "has now", &before);
            for status in end.status.iter().flatten() {
                is_synced &= *status == Status::Synced;
                answer(device, status, &mut play.found, None);
            }
        }
        if is_synced && changes(&play.world) == before {
            return Some(round);
        }
    }
    None
}

fn check(seed: u64, rules: Rules, findings: &mut Findings) {
    let mut play = play(seed, rules);
    findings.runs += 1;
    let rounds = come_to_rest(&mut play);
    let mut found = std::mem::take(&mut play.found);
    match rounds {
        Some(rounds) => findings.count(format!("rest after {rounds:2} rounds"), 1),
        None => found.push("LOST: no rest".to_owned()),
    }
    let first = State::of(&Content::from_file(&play.devices[0].disk).unwrap().database);
    for device in &play.devices[1..] {
        let own = State::of(&Content::from_file(&device.disk).unwrap().database);
        for what in first.disagreements(&own) {
            found.push(format!("LOST: devices are not the same: {what}"));
        }
    }
    for place in &play.world.lock().unwrap().places {
        match place
            .database()
            .map(|file| Content::from_file(&file.content))
        {
            Some(Ok(content)) => {
                for what in State::of(&content.database).disagreements(&first) {
                    found.push(format!("LOST: the place is not the same: {what}"));
                }
            }
            other => found.push(format!("UNREADABLE: {other:?}")),
        }
    }
    for what in play
        .truth
        .check(&first, rules.has_right_clocks && !rules.has_old_files)
    {
        found.push(format!("LOST: {what}"));
    }
    for (name, count) in play.counts {
        findings.count(name, count);
    }
    let world = play.world.lock().unwrap();
    for what in found {
        // The identifiers are random, so only the kind counts.
        let class: String = what.split(&['(', '{', '"'][..]).next().unwrap().to_owned();
        let trace = world.trace.join("\n    ");
        let places: Vec<_> = world.places.iter().map(|place| place.kind).collect();
        findings.add(
            class,
            &format!("seed {seed}, {places:?}: {what}\n    {trace}"),
        );
    }
}

/// What is so after a call that went wrong. Mostly everything works again.
pub(crate) fn then(dice: &mut Dice) -> Then {
    let all = [
        Then::Good,
        Then::Good,
        Then::Dead,
        Then::Crash,
        Then::Locked,
    ];
    dice.one_of(&all).unwrap()
}

fn run(name: &str, rules: Rules) {
    let all = share_out(seeds(150), |seed, findings| {
        let mut own = Findings::default();
        if catch_unwind(AssertUnwindSafe(|| check(seed, rules, &mut own))).is_err() {
            own.add("LOST: a panic".to_owned(), &format!("seed {seed}"));
        }
        findings.join(own);
    });
    all.end(name, |_| false);
}

#[test]
fn the_last_one_has_his_will() {
    run("family", QUIET);
}

#[test]
fn nothing_is_lost_with_faults() {
    run(
        "family with faults",
        Rules {
            has_faults: true,
            ..QUIET
        },
    );
}

#[test]
fn nothing_is_lost_with_wrong_clocks() {
    run(
        "family with wrong clocks",
        Rules {
            has_faults: true,
            has_right_clocks: false,
            ..QUIET
        },
    );
}

#[test]
fn nothing_is_lost_with_limits_and_old_files() {
    run(
        "family with limits and old files",
        Rules {
            has_faults: true,
            has_right_clocks: false,
            has_limits: true,
            has_old_files: true,
        },
    );
}
