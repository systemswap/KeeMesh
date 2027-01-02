//! What a wrong clock can do, and whether the user is asked before it does it
//! (SYNC-24).

use std::sync::{Arc, Mutex};

use keemesh_core::{edit, model::Uuid};
use keemesh_sync::status::Status;

use crate::{
    device::{Device, EVERYTHING},
    findings::{empty_file, pass},
    place::{Kind, Place, World},
};

const OWN: Uuid = Uuid::from_bytes([1; 16]);

/// What the device with the wrong clock does first. The other one changes the same entry
/// half a minute later.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum First {
    Changes,
    Deletes,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Outcome {
    /// What the entry says at last, or `None` if it is gone.
    current: Option<String>,
    /// Whether the change of the other device is still somewhere.
    is_kept: bool,
    /// Whether anybody was asked before.
    is_asked: bool,
}

fn play(first: First, offset: i64, is_corrected: bool) -> Outcome {
    let world: Arc<Mutex<World>> = World::new(vec![Place::new(Kind::Share)]);
    let file = empty_file();
    let [mut wrong, mut right] = [0, 1].map(|number| Device::new(number, &world, vec![0], &file));
    right.enter(OWN, "in the beginning");
    for device in [&mut right, &mut wrong] {
        assert_eq!(device.sync().status.unwrap(), [Status::Synced]);
        pass(&world, 3_600_000);
    }
    wrong.offset = offset * 1000;
    match first {
        First::Changes => wrong.enter(OWN, "first"),
        First::Deletes => wrong.edit(|content, now| {
            edit::delete_permanently(&mut content.database, OWN, now).unwrap();
        }),
    }
    if is_corrected {
        wrong.offset = 0;
    }
    pass(&world, 30_000);
    right.enter(OWN, "later");
    pass(&world, 30_000);
    let mut is_asked = false;
    for _ in 0..2 {
        for device in [&mut wrong, &mut right] {
            let end = device.sync();
            if matches!(end.status.unwrap()[0], Status::Confirm(_)) {
                is_asked = true;
                device.sync_with(EVERYTHING, None);
            }
            pass(&world, 30_000);
        }
    }
    let is_kept = right
        .facts()
        .iter()
        .any(|fact| fact.text == "Password=later");
    let entry = right.memory.database.entry(OWN);
    let current = entry.map(|entry| entry.current.text("Password").to_owned());
    Outcome {
        current,
        is_kept,
        is_asked,
    }
}

/// Half a minute lies between both. A clock that is wrong by less changes nothing. One
/// that is wrong by more than five minutes does nothing without a question. If it was set
/// right before the sync, only a change that lies more than a day in the future tells
/// that something was wrong.
#[test]
fn a_wrong_clock_is_noticed_before_it_decides() {
    const MINUTE: i64 = 60;
    const DAY: i64 = 86_400;
    const YEAR: i64 = 31_536_000;
    println!("first, offset, corrected: current, kept, asked");
    for first in [First::Changes, First::Deletes] {
        for offset in [
            -20 * YEAR,
            -YEAR,
            -6 * MINUTE,
            -4 * MINUTE,
            0,
            20,
            40,
            4 * MINUTE,
            6 * MINUTE,
            3600,
            DAY - 3600,
            DAY + 3600,
            YEAR,
            20 * YEAR,
        ] {
            for is_corrected in [false, true] {
                let own = play(first, offset, is_corrected);
                let case = format!("{first:?}, {offset}, {is_corrected}");
                println!("{case}: {own:?}");
                let is_later = offset >= 30;
                // The one who was later has his will if the clocks say so as well.
                let has_won = own.current.as_deref() == Some("later");
                assert_eq!(has_won, !is_later, "{case}");
                // Nothing that was entered is gone but for a deletion.
                assert_eq!(own.is_kept, first == First::Changes || !is_later, "{case}");
                let expected = if is_corrected {
                    offset > DAY + 2 * MINUTE
                } else {
                    offset.abs() > 5 * MINUTE
                };
                assert_eq!(own.is_asked, expected, "{case}");
            }
        }
    }
}
