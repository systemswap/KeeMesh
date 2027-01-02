//! A target that gives a content which does not belong to what it says about the file:
//! an old one from a cache, or only the beginning of it.

use std::sync::{Arc, Mutex};

use keemesh_core::model::Uuid;
use keemesh_sync::status::Status;

use crate::{
    book::facts_in,
    device::{Device, EVERYTHING, NOTHING},
    faults::{Fault, Part, Then, Wrong},
    findings::{empty_file, pass, put, unseen},
    place::{KINDS, Kind, Place, World},
};

const OWN: Uuid = Uuid::from_bytes([1; 16]);
const OTHER: Uuid = Uuid::from_bytes([2; 16]);

/// Two devices that know the place.
fn family(kind: Kind) -> (Arc<Mutex<World>>, Device, Device) {
    let world = World::new(vec![Place::new(kind)]);
    let file = empty_file();
    let [mut one, mut two] = [0, 1].map(|number| Device::new(number, &world, vec![0], &file));
    one.enter(OWN, "the first");
    for device in [&mut one, &mut two] {
        assert_eq!(device.sync().status.unwrap(), [Status::Synced]);
        pass(&world, 60_000);
    }
    (world, one, two)
}

pub(crate) fn has(device: &Device, text: &str) -> bool {
    device.facts().iter().any(|fact| fact.text.ends_with(text))
}

pub(crate) fn there(world: &Mutex<World>, text: &str) -> bool {
    let world = world.lock().unwrap();
    let file = world.places[0].database().unwrap();
    let facts = facts_in(&file.content).unwrap();
    facts.iter().any(|fact| fact.text.ends_with(text))
}

/// The number of the call in which a device loads the file the first time.
const LOAD: usize = 1;

/// Two devices with a change each, which makes both files equally long. The one of the
/// first device is at the place. With `has_ended` its program has ended in that moment.
fn family_with_changes(kind: Kind, has_ended: bool) -> (Arc<Mutex<World>>, Device, Device) {
    // Which call brings the file there differs from kind to kind.
    for at in 0..10 {
        let (world, mut one, mut two) = family(kind);
        one.enter(OWN, "changed here");
        two.enter(OWN, "changed thar");
        assert_eq!(one.disk.len(), two.disk.len());
        let fault = Fault {
            at,
            wrong: Wrong::NoAnswer,
            then: Then::Crash,
        };
        one.sync_with(NOTHING, has_ended.then_some(fault));
        if there(&world, "changed here") {
            return (world, one, two);
        }
    }
    panic!("the file of the first device never gets to {kind:?}");
}

/// A cache has given the content from before the last change, but the right size and
/// time. What is remembered of the file must not belong to these two: the change of the
/// other device would never come here, and the next change from here would replace it
/// unseen.
#[test]
fn an_old_content_with_new_attributes_is_not_taken_for_the_file() {
    for kind in KINDS {
        for has_change in [false, true] {
            let (world, mut one, mut two) = family(kind);
            two.enter(OTHER, "from the other device");
            assert_eq!(two.sync().status.unwrap(), [Status::Synced]);
            pass(&world, 60_000);
            if has_change {
                one.enter(OWN, "changed here");
            }
            let fault = Fault {
                at: LOAD,
                wrong: Wrong::Old,
                then: Then::Good,
            };
            let what = format!("{kind:?}, {has_change}");
            one.sync_with(NOTHING, Some(fault));
            pass(&world, 60_000);
            assert!(there(&world, "from the other device"), "{what}");
            assert_eq!(unseen(&world), Vec::<String>::new(), "{what}");
            // From here on everything is as it should be.
            assert_eq!(one.sync().status.unwrap(), [Status::Synced], "{what}");
            assert!(has(&one, "from the other device"), "{what}");
            one.enter(OWN, "changed later");
            pass(&world, 60_000);
            one.sync();
            assert_eq!(unseen(&world), Vec::<String>::new(), "{what}");
        }
    }
}

/// The same, and both files have the same size, so only the content tells them apart. The
/// old one is from here. The other device had looked at the place before it got there. If
/// the program has ended while it sent the file, it does not even know that it did.
#[test]
fn an_old_content_of_the_same_size_is_not_taken_for_the_file() {
    for kind in KINDS {
        for next in ["nothing", "changed", "changed and locked", "ended"] {
            let (world, mut one, two) = family_with_changes(kind, next == "ended");
            pass(&world, 5_000);
            put(&world, 0, two.disk.clone());
            pass(&world, 60_000);
            if next.starts_with("changed") {
                one.enter(OWN, "changed later");
            }
            let fault = Fault {
                at: LOAD,
                wrong: Wrong::Old,
                then: Then::Good,
            };
            if next == "changed and locked" {
                one.sync_locked_with(Some(fault));
            } else {
                one.sync_with(NOTHING, Some(fault));
            }
            pass(&world, 60_000);
            let what = format!("{kind:?}, {next}");
            assert_eq!(one.sync().status.unwrap(), [Status::Synced], "{what}");
            assert!(there(&world, "changed thar"), "{what}");
            assert!(has(&one, "changed thar"), "{what}");
        }
    }
}

/// A file was sent from here and did not arrive, and another device has written since
/// then. What the place gives of that file is no rest of the one from here, although it
/// ends within the header.
#[test]
fn a_short_answer_is_no_rest_of_a_file_from_here() {
    for kind in KINDS {
        for part in [Part::Nothing, Part::Beginning] {
            for is_locked in [false, true] {
                let (world, mut one, mut two) = family(kind);
                one.enter(OWN, "changed here");
                one.send_in_vain();
                pass(&world, 60_000);
                two.enter(OTHER, "from the other device");
                two.sync_with(EVERYTHING, None);
                pass(&world, 60_000);
                let what = format!("{kind:?}, {part:?}, {is_locked}");
                assert!(there(&world, "from the other device"), "{what}");
                let fault = Fault {
                    at: LOAD,
                    wrong: Wrong::Short(part),
                    then: Then::Good,
                };
                if is_locked {
                    one.sync_locked_with(Some(fault));
                } else {
                    one.sync_with(NOTHING, Some(fault));
                }
                assert!(there(&world, "from the other device"), "{what}");
            }
        }
    }
}

/// Some servers store files in another form and say how large that is. This is no reason
/// to refuse them, but nothing is remembered as proven there.
#[test]
fn a_server_that_says_another_size_all_the_time_works() {
    let (world, mut one, mut two) = family(Kind::Versions);
    world.lock().unwrap().places[0].wrong_size = 7;
    for round in 0..3 {
        for device in [&mut one, &mut two] {
            let text = format!("round {round}, device {}", device.number);
            device.enter(OWN, &text);
            pass(&world, 60_000);
            assert_eq!(device.sync().status.unwrap(), [Status::Synced]);
            assert!(there(&world, &text));
            assert_eq!(device.known[0].fingerprint.as_ref().unwrap().seen_at, None);
        }
    }
    assert_eq!(unseen(&world), Vec::<String>::new());
    one.sync();
    assert_eq!(one.facts(), two.facts());
}
