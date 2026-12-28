//! Work while a file is read.

use base64::{Engine, engine::general_purpose::STANDARD};
use keemesh_core::{kdbx::Limits, xml};
use sha2::{Digest, Sha256};

use crate::{
    Work, assert_says,
    doc::{TOP, unlocked, with_top},
};

/// An entry without an identifier gets one that is a hash of its name and a
/// number, and the number goes up as long as the identifier is taken. Here
/// ten thousand groups have taken them, and the name is long.
#[test]
fn an_identifier_that_is_taken_again_and_again() {
    let prepare = || {
        let name = "a".repeat(4 << 20);
        let mut start = Sha256::new();
        start.update(b"KeeMesh: object without an identifier\0");
        // An entry with a group above it and without a time.
        start.update([2, 1, 0]);
        start.update(STANDARD.decode(TOP).unwrap());
        start.update([0; 8]);
        start.update((name.len() as u64).to_le_bytes());
        start.update(&name);
        let groups: String = (0..10_000_u64)
            .map(|number| {
                let hash = start.clone().chain_update(number.to_le_bytes()).finalize();
                let uuid = STANDARD.encode(&hash[..16]);
                format!("<Group><UUID>{uuid}</UUID></Group>")
            })
            .collect();
        let title = format!("<String><Key>Title</Key><Value>{name}</Value></String>");
        let file = unlocked(&with_top(&format!("{groups}<Entry>{title}</Entry>")), &[]);
        let last = start.chain_update(10_000_u64.to_le_bytes()).finalize();
        let work = move || {
            let (database, _) = xml::read(&file.payload, &Limits::DESKTOP).unwrap();
            let uuid = database.root.entries[0].uuid();
            // The first one that is free, so all of them were tried.
            (uuid.as_bytes()[..] == last[..16]).to_string()
        };
        Box::new(work) as Work
    };
    let test = "reading::an_identifier_that_is_taken_again_and_again";
    assert_says(test, prepare, "true");
}
