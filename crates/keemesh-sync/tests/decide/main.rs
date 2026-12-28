//! Every decision with every combination of what can be known (TEST-20).
//!
//! The expectation is a list of situations in words of their own, not the code
//! once more: each combination has to fit exactly one of them. So a situation
//! that nobody has thought of is found as well as one that is decided twice.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

mod files;
mod locked;
mod looks;
mod writes;

use std::fmt::Debug;

use keemesh_sync::{
    decide::Agreed,
    fingerprint::Checksum,
    target::{Attributes, Capabilities, Look, Moment},
};

/// One situation: its name, whether a case belongs to it, and what follows.
type Situation<C, D> = (&'static str, fn(&C) -> bool, D);

/// Checks that every case fits exactly one situation and is decided like that,
/// and that every situation occurs.
fn check<C: Debug, D: PartialEq + Debug>(
    cases: &[C],
    situations: &[Situation<C, D>],
    decide: impl Fn(&C) -> D,
) {
    let mut found = vec![0; situations.len()];
    for case in cases {
        let fitting = situations.iter().enumerate();
        let fitting: Vec<_> = fitting.filter(|(_, (_, fits, _))| fits(case)).collect();
        let [(number, (name, _, expected))] = fitting[..] else {
            let names: Vec<_> = fitting.iter().map(|(_, (name, ..))| name).collect();
            panic!("{case:?} fits {names:?}");
        };
        found[number] += 1;
        assert_eq!(decide(case), *expected, "{name}: {case:?}");
    }
    for (count, (name, ..)) in found.iter().zip(situations) {
        assert!(*count > 0, "nothing is ever like this: {name}");
    }
}

const BOTH: [bool; 2] = [false, true];

/// All sixteen permissions.
fn all_permissions() -> Vec<Agreed> {
    let all = (0..16).map(|number| Agreed {
        create_again: number & 1 > 0,
        replace_unreadable: number & 2 > 0,
        other_clock: number & 4 > 0,
        conversion: number & 8 > 0,
    });
    all.collect()
}

fn all_capabilities() -> Vec<Capabilities> {
    let all = BOTH.into_iter().flat_map(|checks_versions| {
        BOTH.map(|is_writable| Capabilities {
            checks_versions,
            is_writable,
            needs_extension: false,
        })
    });
    all.collect()
}

/// The checksum of a content that is only a number.
fn sum(number: u8) -> Checksum {
    Checksum::of(&[number])
}

/// A look at a target that tells nothing.
const NOTHING_TOLD: Look = Look {
    attributes: Attributes {
        size: None,
        modified: None,
        changed: None,
        id: None,
        version: None,
    },
    clock: None,
};

/// The time of the device in all cases.
const NOW: i64 = 1_800_000_000;

fn at(seconds: i64) -> Moment {
    Moment::from_seconds(seconds)
}
