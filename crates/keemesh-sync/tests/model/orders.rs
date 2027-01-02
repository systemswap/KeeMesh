//! Two devices that sync at the same time, in every order in which their calls can
//! reach the place.
//!
//! Two calls that have nothing to do with each other give the same result in both
//! orders, so only one of them is gone.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

use keemesh_core::model::Uuid;
use keemesh_sync::status::Status;

use crate::{
    acts::Dice,
    book::Book,
    device::{Device, NOTHING},
    family::then,
    faults::{Fault, Part, TargetErrorKind, Then, Wrong, wrongs},
    findings::{Findings, empty_file, is_complete, pass, rest, seeds, share_out, unseen},
    place::{KINDS, Kind, Place, World},
    turns::{Conductor, is_independent},
    way::Before,
};

/// So many devices sync at the same time at most.
const MOST: usize = 3;

/// How a device syncs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Open,
    Locked,
}

/// What is so at the beginning.
#[derive(Debug, Clone, Copy)]
struct Scene {
    kind: Kind,
    modes: [Mode; MOST],
    count: usize,
    /// Whether the files of both have the same size.
    has_same_size: bool,
}

fn uuid(number: usize) -> Uuid {
    Uuid::from_bytes([u8::try_from(number + 1).unwrap(); 16])
}

fn begin(scene: Scene) -> (Arc<Mutex<World>>, Vec<Device>) {
    let world = World::new(vec![Place::new(scene.kind)]);
    let file = empty_file();
    let count = scene.count;
    let mut devices: Vec<_> = (0..count)
        .map(|number| Device::new(number, &world, vec![0], &file))
        .collect();
    devices[0].enter(uuid(20), "the first");
    for device in &mut devices {
        assert_eq!(device.sync().status.unwrap(), [Status::Synced]);
        pass(&world, 30_000);
    }
    for (number, device) in devices.iter_mut().enumerate() {
        let text = if scene.has_same_size {
            format!("text {number}")
        } else {
            format!("text {number} {}", "more ".repeat(number * 9))
        };
        device.enter(uuid(number), &text);
    }
    pass(&world, 30_000);
    (world, devices)
}

/// Plays one order. `choose` gets the devices that wait with their next calls, and the
/// last call; it gives the device that goes on, or `None` if the order is the same as
/// another one. Returns whether it was a new one.
fn play(
    scene: Scene,
    faults: [Option<Fault>; MOST],
    findings: &mut Findings,
    mut choose: impl FnMut(&[(usize, String)], Option<&(usize, String)>) -> Option<usize>,
) -> bool {
    let (world, mut devices) = begin(scene);
    let conductor = Conductor::new(scene.count);
    let mut is_double = false;
    let mut order = String::new();
    let failures = AtomicUsize::new(0);
    thread::scope(|scope| {
        for (number, device) in devices.iter_mut().enumerate() {
            let own = Arc::clone(&conductor);
            let before: Before = Arc::new(move |device, what| own.wait(device, what));
            device.before_call = Some(before);
            let (conductor, failures) = (&conductor, &failures);
            scope.spawn(move || {
                let _part = conductor.until_dropped(number);
                let end = match scene.modes[number] {
                    Mode::Open => device.sync_with(NOTHING, faults[number]),
                    Mode::Locked => device.sync_locked(),
                };
                failures.fetch_add(end.has_failed.into(), Ordering::Relaxed);
                device.before_call = None;
            });
        }
        let mut last: Option<(usize, String)> = None;
        conductor.conduct(|waiting| {
            let chosen = if is_double {
                None
            } else {
                choose(waiting, last.as_ref())
            };
            // To the end somehow.
            let device = chosen.unwrap_or_else(|| {
                is_double = true;
                waiting[0].0
            });
            order.push_str(&device.to_string());
            last = waiting
                .iter()
                .find(|(number, _)| *number == device)
                .cloned();
            device
        });
    });
    if is_double {
        return false;
    }
    // An order in which nothing has gone wrong is none of a test with a fault.
    let has_fault = faults.iter().any(Option::is_some);
    findings.runs += usize::from(!has_fault || failures.into_inner() > 0);
    let mut book = Book::default();
    for device in &devices {
        book.join(&device.entered);
    }
    let mut found = rest(&world, &mut devices, &book);
    found.extend(unseen(&world));
    let world = world.lock().unwrap();
    for what in found {
        let trace = world.trace.join("\n    ");
        let case = format!("{scene:?}, {faults:?}, {order}\n    {trace}");
        findings.add(format!("{:?}: {what}", scene.kind), &case);
    }
    true
}

/// Goes every order, one after the other, as a clock does: the last choice first.
fn all_orders(scene: Scene, faults: [Option<Fault>; MOST], findings: &mut Findings) {
    // What was chosen, and out of how many.
    let mut choices: Vec<(usize, usize)> = Vec::new();
    loop {
        let mut step = 0;
        let mut own = std::mem::take(&mut choices);
        play(scene, faults, findings, |waiting, last| {
            // What is the same as another order in which these two are the other way
            // round is left out.
            let is_new = |(device, what): &&(usize, String)| {
                last.is_none_or(|(before, was)| device >= before || !is_independent(what, was))
            };
            let possible: Vec<usize> = waiting.iter().filter(is_new).map(|it| it.0).collect();
            if possible.is_empty() {
                return None;
            }
            if step == own.len() {
                own.push((0, possible.len()));
            }
            let (choice, count) = &mut own[step];
            assert_eq!(*count, possible.len(), "not the same course");
            step += 1;
            Some(possible[*choice])
        });
        own.truncate(step);
        while let Some((choice, count)) = own.pop() {
            if choice + 1 < count {
                own.push((choice + 1, count));
                break;
            }
        }
        if own.is_empty() {
            return;
        }
        choices = own;
    }
}

/// A target that checks versions never lets a device replace what it has not seen.
fn is_unseen(what: &str) -> bool {
    let checks_versions = ["Versions:", "Cloud:", "DirectVersions:"];
    let is_checked = checks_versions.iter().any(|kind| what.starts_with(kind));
    what.contains("OVERWRITTEN") && is_checked
}

#[test]
fn two_devices_in_every_order() {
    let mut scenes = Vec::new();
    for kind in KINDS {
        for modes in [
            [Mode::Open, Mode::Open],
            [Mode::Open, Mode::Locked],
            [Mode::Locked, Mode::Locked],
        ] {
            for has_same_size in [true, false] {
                let modes = [modes[0], modes[1], Mode::Open];
                let count = 2;
                scenes.push(Scene {
                    kind,
                    modes,
                    count,
                    has_same_size,
                });
            }
        }
    }
    let all = share_out(scenes, |scene, findings| {
        let before = findings.runs;
        all_orders(scene, [None; MOST], findings);
        let [one, other, _] = scene.modes;
        let what = format!("{:?} {one:?} {other:?}", scene.kind);
        findings.count(what, findings.runs - before);
    });
    all.end("two devices", is_unseen);
}

/// The same, and one call of the first device goes wrong. Usually only a small part of
/// these cases.
#[test]
fn two_devices_in_every_order_with_a_fault_in_every_call() {
    const WRONGS: [Wrong; 12] = [
        Wrong::NoAnswer,
        Wrong::Late(0),
        Wrong::Late(2),
        Wrong::Part(Part::Beginning),
        Wrong::Part(Part::Half),
        Wrong::Slowly(Part::Half, 2),
        Wrong::WellButLate(2),
        Wrong::Lie,
        Wrong::Short(Part::Half),
        Wrong::Page,
        Wrong::Old,
        Wrong::Fails(TargetErrorKind::NotReachable),
    ];
    let mut tasks = Vec::new();
    for kind in KINDS {
        for other in [Mode::Open, Mode::Locked] {
            for wrong in WRONGS {
                for then in [Then::Good, Then::Crash, Then::Locked] {
                    let scene = Scene {
                        kind,
                        modes: [Mode::Open, other, Mode::Open],
                        count: 2,
                        has_same_size: true,
                    };
                    tasks.push((scene, wrong, then));
                }
            }
        }
    }
    let every = if is_complete() { 1 } else { 89 };
    let all = share_out(tasks.into_iter().step_by(every), |task, findings| {
        let (scene, wrong, then) = task;
        let before = findings.runs;
        for at in 0..14 {
            let fault = Fault { at, wrong, then };
            if can_happen(scene, fault) {
                all_orders(scene, [Some(fault), None, None], findings);
            }
        }
        findings.count(format!("{:?}", scene.kind), findings.runs - before);
    });
    all.end("two devices with a fault", is_unseen);
}

/// Whether this fault is not the same as another one. Without the other device there can
/// be fewer calls, so a fault that does not happen then can happen with it.
fn can_happen(scene: Scene, fault: Fault) -> bool {
    let (_, mut devices) = begin(scene);
    let end = devices[0].sync_with(NOTHING, Some(fault));
    !end.has_failed || !end.is_double
}

/// Three devices, and calls that go wrong, in random orders.
#[test]
fn three_devices_in_random_orders() {
    let wrongs = wrongs();
    let all = share_out(seeds(300), |seed, findings| {
        let mut dice = Dice::new(seed);
        let scene = Scene {
            kind: dice.one_of(&KINDS).unwrap(),
            modes: [(); MOST].map(|()| {
                if dice.once_in(4) {
                    Mode::Locked
                } else {
                    Mode::Open
                }
            }),
            count: MOST,
            has_same_size: dice.once_in(2),
        };
        let has_faults = dice.once_in(2);
        let faults = [(); MOST].map(|()| {
            (has_faults && dice.once_in(2)).then(|| Fault {
                at: dice.below(12),
                wrong: dice.one_of(&wrongs).unwrap(),
                then: then(&mut dice),
            })
        });
        play(scene, faults, findings, |waiting, _| {
            Some(waiting[dice.below(waiting.len())].0)
        });
        let name = if has_faults { "with" } else { "without" };
        findings.count(format!("{:?} {name} faults", scene.kind), 1);
    });
    all.end("three devices", is_unseen);
}
