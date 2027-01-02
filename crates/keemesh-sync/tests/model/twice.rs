//! Two syncs that go wrong, one after the other.

use crate::{
    book::Book,
    breaks::{Case, SECOND, Start, THIRD},
    device::NOTHING,
    faults::{Fault, Then, wrongs},
    findings::{Findings, is_complete, pass, rest, share_out, unseen},
    place::{KINDS, Kind},
};

/// What happens between two syncs that go wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Between {
    Nothing,
    Changes,
    OtherSyncs,
    Both,
}

const BETWEEN: [Between; 4] = [
    Between::Nothing,
    Between::Changes,
    Between::OtherSyncs,
    Between::Both,
];

fn play(kind: Kind, faults: [Fault; 2], between: Between, findings: &mut Findings) -> bool {
    let Case {
        world,
        mut a,
        mut b,
    } = Case::new(kind, Start::Quiet);
    let end = a.sync_with(NOTHING, Some(faults[0]));
    assert!(end.has_failed);
    pass(&world, 30_000);
    if matches!(between, Between::Changes | Between::Both) {
        a.enter(SECOND, "second again");
    }
    if matches!(between, Between::OtherSyncs | Between::Both) {
        b.enter(THIRD, "third again");
        b.sync();
        pass(&world, 30_000);
    }
    let end = a.sync_with(NOTHING, Some(faults[1]));
    if !end.has_failed {
        return false;
    }
    if end.is_double {
        return true;
    }
    findings.runs += 1;
    let mut book = Book::default();
    let mut devices = [a, b];
    for device in &devices {
        book.join(&device.entered);
    }
    let mut found = rest(&world, &mut devices, &book);
    found.extend(unseen(&world));
    let world = world.lock().unwrap();
    for what in found {
        let [one, other] = faults;
        let class = format!(
            "{kind:?}: {:?}, {:?}, {between:?}: {what}",
            one.then, other.then
        );
        let case = format!("{faults:?}\n    {}", world.trace.join("\n    "));
        findings.add(class, &case);
    }
    true
}

/// Every fault in every call of two syncs, one after the other. Usually a small part of
/// them, which is another one for each kind of target.
#[test]
fn two_faults_in_a_row() {
    let every = if is_complete() { 1 } else { 397 };
    let mut tasks = Vec::new();
    for kind in KINDS {
        for then in [Then::Good, Then::Locked, Then::Crash] {
            // Which faults there are at all.
            for wrong in wrongs() {
                for at in 0.. {
                    let fault = Fault { at, wrong, then };
                    let mut case = Case::new(kind, Start::Quiet);
                    let end = case.a.sync_with(NOTHING, Some(fault));
                    if !end.has_failed {
                        break;
                    }
                    if !end.is_double {
                        tasks.push((kind, fault));
                    }
                }
            }
        }
    }
    let tasks = tasks.into_iter().step_by(every);
    let all = share_out(tasks, |(kind, first), findings| {
        for between in BETWEEN {
            for wrong in wrongs() {
                for then in [Then::Good, Then::Crash] {
                    let mut at = 0;
                    while play(kind, [first, Fault { at, wrong, then }], between, findings) {
                        at += 1;
                    }
                }
            }
        }
    });
    all.end("two faults", |_| false);
}
