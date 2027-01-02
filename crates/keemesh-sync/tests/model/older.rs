//! Somebody puts back an older working copy, for example from a backup, after a file was
//! sent from here and no answer came.

use keemesh_core::model::Uuid;

use crate::{
    device::{Device, EVERYTHING, NOTHING},
    faults::{Fault, Then, Wrong},
    findings::{empty_file, pass},
    place::{KINDS, Place, World},
    stale::{has, there},
};

const OWN: Uuid = Uuid::from_bytes([1; 16]);

/// What was sent from here is replaced without a question only by a working copy that has
/// everything in it (SYNC-26). An older one does not know the last change, which is nowhere
/// but at the place then.
#[test]
fn an_older_working_copy_does_not_replace_what_was_sent() {
    let mut count = 0;
    for kind in KINDS {
        for at in 0..10 {
            for is_locked in [false, true] {
                let world = World::new(vec![Place::new(kind)]);
                let mut device = Device::new(0, &world, vec![0], &empty_file());
                device.enter(OWN, "the first");
                device.sync();
                pass(&world, 60_000);
                let older = device.disk.clone();
                device.enter(OWN, "the second");
                let fault = Fault {
                    at,
                    wrong: Wrong::NoAnswer,
                    then: Then::Dead,
                };
                device.sync_with(NOTHING, Some(fault));
                pass(&world, 60_000);
                // Only some calls bring the file there.
                if !there(&world, "the second") {
                    continue;
                }
                count += 1;
                device.disk = older;
                device.restart();
                let what = format!("{kind:?}, {at}, {is_locked}");
                if is_locked {
                    device.sync_locked();
                    assert!(there(&world, "the second"), "{what}");
                    pass(&world, 60_000);
                }
                device.sync_with(EVERYTHING, None);
                assert!(there(&world, "the second"), "{what}");
                assert!(has(&device, "the second"), "{what}");
            }
        }
    }
    assert!(count >= 2 * KINDS.len(), "{count}");
}
