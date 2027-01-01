//! What follows from a look at the target (SYNC-10, SYNC-24, SYNC-32,
//! SYNC-32a).

use keemesh_sync::{
    decide::{AfterLook, Agreed, after_look, is_unchanged},
    fingerprint::{Fingerprint, Known},
    status::{Question, Status},
    target::{Attributes, Capabilities, Look, Moment, Version},
};

use crate::{BOTH, NOW, all_capabilities, all_permissions, at, check, sum};

/// What is found at the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Found {
    NoFile,
    /// The attributes of the fingerprint.
    Same,
    /// Others.
    Different,
}

/// What is remembered of the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Remembered {
    Nothing,
    /// The fingerprint was taken directly after the file was written.
    Unproven,
    /// An earlier version of the program did not note the time of the device.
    WithoutTime,
    /// The clocks differed by something else then.
    OtherClock,
    Proven,
}

#[derive(Debug, Clone, Copy)]
struct Case {
    found: Found,
    remembered: Remembered,
    /// Whether the working copy has arrived completely.
    has_arrived: bool,
    /// The clock of the target in relation to that of the device, in
    /// nanoseconds.
    clock: Option<i64>,
    agreed: Agreed,
    capabilities: Capabilities,
}

const SECOND: i64 = 1_000_000_000;
const FIVE_MINUTES: i64 = 300 * SECOND;
const WRITTEN: i64 = NOW - 100_000;

fn moment(nanoseconds: i64) -> Moment {
    let seconds = nanoseconds.div_euclid(SECOND);
    let rest = nanoseconds.rem_euclid(SECOND);
    Moment::new(NOW + seconds, rest.try_into().unwrap()).unwrap()
}

fn look(size: u64, clock: Option<Moment>) -> Look {
    Look {
        attributes: Attributes {
            size: Some(size),
            modified: Some(at(WRITTEN)),
            changed: Some(at(WRITTEN)),
            id: Some(1),
            version: Some(Version {
                value: "1".to_owned(),
                is_weak: false,
            }),
        },
        clock,
    }
}

fn all_cases() -> Vec<Case> {
    use Remembered::{Nothing, OtherClock, Proven, Unproven, WithoutTime};
    let clocks = [
        None,
        Some(0),
        Some(FIVE_MINUTES),
        Some(-FIVE_MINUTES),
        Some(FIVE_MINUTES + 1),
        Some(-FIVE_MINUTES - 1),
    ];
    let mut cases = Vec::new();
    for found in [Found::NoFile, Found::Same, Found::Different] {
        for remembered in [Nothing, Unproven, WithoutTime, OtherClock, Proven] {
            for has_arrived in BOTH {
                for clock in clocks {
                    for agreed in all_permissions() {
                        cases.extend(all_capabilities().into_iter().map(|capabilities| Case {
                            found,
                            remembered,
                            has_arrived,
                            clock,
                            agreed,
                            capabilities,
                        }));
                    }
                }
            }
        }
    }
    cases
}

impl Case {
    fn look(&self) -> Option<Look> {
        let size = match self.found {
            Found::NoFile => return None,
            Found::Same => 1,
            Found::Different => 2,
        };
        Some(look(size, self.clock.map(moment)))
    }

    fn known(&self) -> Known {
        let age = if self.remembered == Remembered::Unproven {
            2
        } else {
            3
        };
        let clock = (WRITTEN - NOW + age) * SECOND;
        // The clocks differed then by as much as they do now.
        let seen_at = clock - self.clock.unwrap_or_default();
        let seen_at = match self.remembered {
            Remembered::WithoutTime => None,
            Remembered::OtherClock => Some(seen_at + 31 * SECOND),
            _ => Some(seen_at),
        };
        let is_known = self.remembered != Remembered::Nothing;
        Known {
            fingerprint: is_known.then(|| Fingerprint {
                look: look(1, Some(moment(clock))),
                seen_at: seen_at.map(moment),
                checksum: sum(9),
                is_old_format: false,
            }),
            arrived: self.has_arrived.then_some(sum(1)),
            includes: None,
            sent: None,
        }
    }

    fn is_file_gone(&self) -> bool {
        self.found == Found::NoFile && self.remembered != Remembered::Nothing
    }

    fn was_never_there(&self) -> bool {
        self.found == Found::NoFile && self.remembered == Remembered::Nothing
    }

    /// Whether the target is known to be as it was.
    fn is_proven(&self) -> bool {
        self.found == Found::Same && self.remembered == Remembered::Proven && self.clock.is_some()
    }

    /// Whether it has everything as well.
    fn is_done(&self) -> bool {
        self.is_proven() && self.has_arrived
    }

    /// Whether most likely there is nothing to do.
    fn seems_done(&self) -> bool {
        self.found == Found::Same && self.remembered != Remembered::Nothing && self.has_arrived
    }

    fn has_work(&self) -> bool {
        self.found != Found::NoFile && !self.is_done()
    }

    fn is_clock_wrong(&self) -> bool {
        self.clock.is_some_and(|clock| clock.abs() > FIVE_MINUTES)
    }
}

/// What follows, without the times that the question about the clocks names.
#[derive(Debug, PartialEq)]
enum Then {
    Nothing,
    Load,
    Create,
    Missing,
    ReadOnly,
    AskAboutClocks,
}

#[test]
fn after_every_look() {
    let decide = |case: &Case| {
        let look = case.look();
        let (known, now) = (case.known(), at(NOW));
        let after = after_look(
            look.as_ref(),
            &known,
            sum(1),
            case.capabilities,
            case.agreed,
            now,
        );
        match after {
            AfterLook::Nothing => Then::Nothing,
            AfterLook::Load => Then::Load,
            AfterLook::Create => Then::Create,
            AfterLook::Stop(Status::Missing) => Then::Missing,
            AfterLook::Stop(Status::ReadOnly) => Then::ReadOnly,
            AfterLook::Stop(Status::Confirm(Question::Clocks { device, target })) => {
                assert_eq!((device, Some(target)), (now, case.clock.map(moment)));
                Then::AskAboutClocks
            }
            other => panic!("{other:?}"),
        }
    };
    check(
        &all_cases(),
        &[
            (
                "there was a file, and now there is none",
                |it| it.is_file_gone() && !it.agreed.create_again,
                Then::Missing,
            ),
            (
                "the user wants the file back",
                |it| it.is_file_gone() && it.agreed.create_again && it.capabilities.is_writable,
                Then::Create,
            ),
            (
                "the user wants the file back, and we may only read",
                |it| it.is_file_gone() && it.agreed.create_again && !it.capabilities.is_writable,
                Then::ReadOnly,
            ),
            (
                "there never was a file",
                |it| it.was_never_there() && it.capabilities.is_writable,
                Then::Create,
            ),
            (
                "there never was a file, and we may only read",
                |it| it.was_never_there() && !it.capabilities.is_writable,
                Then::ReadOnly,
            ),
            ("everybody has everything", Case::is_done, Then::Nothing),
            (
                "there is something to do, and a clock is wrong",
                |it| {
                    let is_question = it.is_clock_wrong() && !it.agreed.other_clock;
                    it.has_work() && !it.seems_done() && is_question
                },
                Then::AskAboutClocks,
            ),
            (
                "a clock is wrong, and only the proof is missing that nothing is to be done",
                |it| {
                    let is_question = it.is_clock_wrong() && !it.agreed.other_clock;
                    it.has_work() && it.seems_done() && is_question
                },
                Then::Load,
            ),
            (
                "there is something to do, and the user knows about the clock",
                |it| it.has_work() && it.is_clock_wrong() && it.agreed.other_clock,
                Then::Load,
            ),
            (
                "there is something to do",
                |it| it.has_work() && !it.is_clock_wrong(),
                Then::Load,
            ),
        ],
        decide,
    );
}

/// "Unchanged" is said only if it is certain, whatever else is known.
#[test]
fn only_a_proven_fingerprint_says_that_nothing_has_changed() {
    let decide = |case: &Case| {
        case.look()
            .is_some_and(|it| is_unchanged(&it, &case.known(), at(NOW)))
    };
    check(
        &all_cases(),
        &[
            (
                "the same as at a time when that proved something, and no clock was set",
                Case::is_proven,
                true,
            ),
            ("anything else", |it| !it.is_proven(), false),
        ],
        decide,
    );
}
