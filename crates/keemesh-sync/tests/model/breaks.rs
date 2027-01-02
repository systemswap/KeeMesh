//! One fault in one call of one sync, in every combination with what comes after it.

use std::{
    collections::BTreeMap,
    sync::{Arc, LazyLock, Mutex},
};

use keemesh_core::model::Uuid;
use keemesh_sync::status::Status;

use crate::{
    book::Book,
    device::{Device, EVERYTHING, NOTHING},
    faults::{Fault, Then, wrongs},
    findings::{Findings, empty_file, is_complete, pass, rest, share_out, unseen},
    place::{KINDS, Kind, Place, World},
};

const FIRST: Uuid = Uuid::from_bytes([1; 16]);
pub(crate) const SECOND: Uuid = Uuid::from_bytes([2; 16]);
pub(crate) const THIRD: Uuid = Uuid::from_bytes([3; 16]);

/// What the device does after the sync that went wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum After {
    Syncs,
    StartsAgain,
    Changes,
    IsLocked,
    /// The user changes something, and the program is closed before it syncs.
    ChangesAndIsLocked,
    /// The same, and the program starts again.
    ChangesAndStartsAgain,
    /// The other device of the family comes first.
    ComesLater,
    /// The other one has a change of its own.
    ComesAfterAChange,
}

const AFTER: [After; 8] = [
    After::Syncs,
    After::StartsAgain,
    After::Changes,
    After::IsLocked,
    After::ChangesAndIsLocked,
    After::ChangesAndStartsAgain,
    After::ComesLater,
    After::ComesAfterAChange,
];

/// What is at the place and on the devices before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Start {
    /// Both devices know the place, and only this one has a change.
    Quiet,
    /// The other one has put a change there.
    BothChanged,
    /// Nothing is there yet.
    Empty,
}

const STARTS: [Start; 3] = [Start::Quiet, Start::BothChanged, Start::Empty];

/// A place and two devices before the sync that goes wrong.
pub(crate) struct Case {
    pub(crate) world: Arc<Mutex<World>>,
    pub(crate) a: Device,
    pub(crate) b: Device,
}

impl Case {
    /// The beginning is the same each time, so it is made only once.
    pub(crate) fn new(kind: Kind, start: Start) -> Self {
        static KNOWN: LazyLock<BTreeMap<(Kind, Start), Mutex<Case>>> = LazyLock::new(|| {
            let all = KINDS
                .iter()
                .flat_map(|kind| STARTS.map(|start| (*kind, start)));
            all.map(|(kind, start)| ((kind, start), Mutex::new(Case::make(kind, start))))
                .collect()
        });
        let known = KNOWN[&(kind, start)].lock().unwrap();
        let world = Arc::new(Mutex::new(known.world.lock().unwrap().clone()));
        Self {
            a: known.a.copy_to(&world),
            b: known.b.copy_to(&world),
            world,
        }
    }

    fn make(kind: Kind, start: Start) -> Self {
        let world = World::new(vec![Place::new(kind)]);
        let file = empty_file();
        let mut a = Device::new(0, &world, vec![0], &file);
        let mut b = Device::new(1, &world, vec![0], &file);
        a.enter(FIRST, "first");
        if start != Start::Empty {
            assert_eq!(a.sync().status.unwrap(), [Status::Synced]);
            let mut world = world.lock().unwrap();
            world.now += 60_000;
            drop(world);
            assert_eq!(b.sync().status.unwrap(), [Status::Synced]);
            pass(&a.world, 60_000);
            b.enter(THIRD, "third");
            a.enter(SECOND, "second");
            a.enter(FIRST, "first again");
        }
        if start == Start::BothChanged {
            assert_eq!(b.sync().status.unwrap(), [Status::Synced]);
        }
        pass(&world, 60_000);
        Self { world, a, b }
    }
}

fn play(kind: Kind, start: Start, fault: Fault, after: After, findings: &mut Findings) -> bool {
    let mut case = Case::new(kind, start);
    let agreed = if start == Start::Empty {
        EVERYTHING
    } else {
        NOTHING
    };
    let end = case.a.sync_with(agreed, Some(fault));
    if !end.has_failed {
        return false;
    }
    if end.is_double {
        return true;
    }
    findings.runs += 1;
    let Case {
        world,
        mut a,
        mut b,
    } = case;
    pass(&world, 30_000);
    match after {
        After::Syncs => drop(a.sync()),
        After::StartsAgain => {
            a.restart();
            a.sync();
        }
        After::Changes => a.enter(SECOND, "second again"),
        After::IsLocked => drop(a.sync_locked()),
        After::ChangesAndIsLocked => {
            a.enter(SECOND, "second again");
            a.sync_locked();
        }
        After::ChangesAndStartsAgain => {
            a.enter(SECOND, "second again");
            a.restart();
            a.sync_locked();
        }
        After::ComesLater => drop(b.sync()),
        After::ComesAfterAChange => {
            b.enter(THIRD, "third again");
            b.sync();
        }
    }
    let mut book = Book::default();
    let mut devices = [a, b];
    for device in &devices {
        book.join(&device.entered);
    }
    let mut found = rest(&world, &mut devices, &book);
    found.extend(unseen(&world));
    let name = format!(
        "{kind:?}, {start:?}, call {} {:?}, {:?}, {after:?}",
        fault.at, fault.wrong, fault.then
    );
    let world = world.lock().unwrap();
    for what in found {
        let class = format!("{kind:?}: {:?}, {after:?}: {what}", fault.then);
        let trace = world.trace.join("\n    ");
        findings.add(class, &format!("{name}\n    {trace}"));
    }
    true
}

/// Every fault in every call, and everything that can come after it. Usually every
/// seventh of these courses.
#[test]
fn one_fault_in_every_call() {
    let every = if is_complete() { 1 } else { 7 };
    let mut tasks = Vec::new();
    for kind in KINDS {
        for start in STARTS {
            for wrong in wrongs() {
                for then in [Then::Good, Then::Dead, Then::Crash, Then::Locked] {
                    tasks.extend(AFTER.map(|after| (kind, start, wrong, then, after)));
                }
            }
        }
    }
    let tasks = tasks.into_iter().step_by(every);
    let all = share_out(tasks, |(kind, start, wrong, then, after), findings| {
        let mut at = 0;
        while play(kind, start, Fault { at, wrong, then }, after, findings) {
            at += 1;
        }
    });
    all.end("one fault", |_| false);
}
