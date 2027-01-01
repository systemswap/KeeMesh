//! What follows from the content of a file (SYNC-24, SYNC-29a, PW-10).

use keemesh_core::{
    Error,
    error::{
        Damage, DocumentProblem, EditProblem, FieldProblem, KdfParameter, KeyFileProblem,
        ParameterProblem,
    },
    kdbx::{Cost, CostKind, LimitKind},
    key::ComponentKind,
    merge::MergeProblem,
};
use keemesh_sync::{
    decide::{AfterLoad, AfterOpen, Agreed, after_load, after_open, because_of},
    fingerprint::{Fingerprint, Known, SaveMark, Sent, SentFile},
    status::{Problem, Question, Status},
    target::{Capabilities, Moment},
};

use crate::{BOTH, NOTHING_TOLD, NOW, all_capabilities, all_permissions, at, check, sum};

/// Contents are numbers. The loaded file is always number 1.
#[derive(Debug)]
struct Loaded {
    fingerprint: Option<u8>,
    arrived: Option<u8>,
    includes: Option<u8>,
    working_copy: u8,
    merged: Option<u8>,
    /// It was sent from here, and the working copy includes it.
    is_sent: bool,
}

impl Loaded {
    fn known(&self) -> Known {
        Known {
            fingerprint: self.fingerprint.map(|number| Fingerprint {
                look: NOTHING_TOLD,
                seen_at: Some(at(NOW)),
                checksum: sum(number),
                is_old_format: false,
            }),
            arrived: self.arrived.map(sum),
            includes: self.includes.map(sum),
            sent: self.is_sent.then(|| Sent {
                files: vec![SentFile {
                    mark: SaveMark::from_bytes([1; 32]),
                    checksum: sum(1),
                }],
                included_in: sum(self.working_copy),
            }),
        }
    }

    /// Whether the target has another file than this device.
    fn is_other(&self) -> bool {
        self.working_copy != 1
    }

    fn is_known(&self) -> bool {
        self.fingerprint == Some(1)
    }

    /// Whether something was changed here since the last sync.
    fn is_changed_here(&self) -> bool {
        self.arrived != Some(self.working_copy)
    }

    /// Whether the working copy certainly includes the file: it is the known one and was
    /// merged, or it was sent from here.
    fn is_older_state(&self) -> bool {
        let is_included = self.includes == Some(self.working_copy);
        self.is_known() && is_included || self.is_sent
    }

    fn is_merged(&self) -> bool {
        self.merged == Some(1)
    }
}

#[test]
fn after_every_load() {
    let mut cases = Vec::new();
    let some = [None, Some(1), Some(2), Some(3)];
    for fingerprint in some {
        for arrived in some {
            for includes in some {
                for working_copy in [1, 2, 3] {
                    let both = some.map(|merged| BOTH.map(|is_sent| (merged, is_sent)));
                    cases.extend(both.into_iter().flatten().map(|(merged, is_sent)| Loaded {
                        fingerprint,
                        arrived,
                        includes,
                        working_copy,
                        merged,
                        is_sent,
                    }));
                }
            }
        }
    }
    check(
        &cases,
        &[
            (
                "the target has the working copy itself",
                |it| !it.is_other(),
                AfterLoad::UpToDate,
            ),
            (
                "nothing has changed, neither there nor here",
                |it| it.is_other() && it.is_known() && !it.is_changed_here(),
                AfterLoad::UpToDate,
            ),
            (
                "something was changed only here",
                |it| {
                    let is_known = it.is_known() && !it.is_changed_here();
                    it.is_other() && !is_known && it.is_older_state()
                },
                AfterLoad::Included,
            ),
            (
                "another working copy is here, and the file is merged already",
                |it| {
                    let is_other = it.is_other() && it.is_changed_here() && !it.is_older_state();
                    is_other && it.is_known() && it.is_merged()
                },
                AfterLoad::Merged,
            ),
            (
                "another working copy is here, perhaps an older one",
                |it| {
                    let is_other = it.is_other() && it.is_changed_here() && !it.is_older_state();
                    is_other && it.is_known() && !it.is_merged()
                },
                AfterLoad::Open,
            ),
            (
                "another device has written, and that is merged already",
                |it| {
                    let is_new = it.is_other() && !it.is_known() && !it.is_older_state();
                    is_new && it.is_merged()
                },
                AfterLoad::Merged,
            ),
            (
                "another device has written",
                |it| {
                    let is_new = it.is_other() && !it.is_known() && !it.is_older_state();
                    is_new && !it.is_merged()
                },
                AfterLoad::Open,
            ),
        ],
        |case| {
            let working_copy = sum(case.working_copy);
            after_load(sum(1), &case.known(), working_copy, case.merged.map(sum))
        },
    );
}

/// What an error says about the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reason {
    /// Nobody can read it.
    Damaged,
    /// Somebody could read it, with another program or on another device.
    NotForUs,
    AnotherKey,
    AnotherDatabase,
    TooExpensive,
    Cancelled,
}

fn costs() -> Vec<Cost> {
    let kind = CostKind::Argon2Memory;
    vec![Cost {
        kind,
        value: 2,
        confirm_from: 1,
    }]
}

fn all_errors() -> Vec<(Error, Reason)> {
    use Reason::{AnotherDatabase, AnotherKey, Cancelled, Damaged, NotForUs, TooExpensive};
    let truncated = FieldProblem::Truncated;
    let damages = [
        Damage::Header(truncated),
        Damage::HeaderHash,
        Damage::BlockFrame(1),
        Damage::BlockHash(1),
        Damage::Padding,
        Damage::Compression,
        Damage::InnerHeader(truncated),
        Damage::Xml,
        Damage::InnerStream,
    ];
    let parameters = [
        (ParameterProblem::Missing, Damaged),
        (ParameterProblem::Duplicate, Damaged),
        (ParameterProblem::WrongType, Damaged),
        (ParameterProblem::OutOfRange, Damaged),
        // Another program may know what this one cannot compute.
        (ParameterProblem::NotSupported, NotForUs),
    ];
    let mut all = vec![
        (Error::NotKdbx, Damaged),
        (Error::Document(DocumentProblem::NoGroups), Damaged),
        (Error::KeePass1File, NotForUs),
        (Error::UnsupportedVersion { major: 9, minor: 0 }, NotForUs),
        (Error::VersionNotWritable { major: 3, minor: 0 }, NotForUs),
        (Error::UnknownCipher([1; 16]), NotForUs),
        (Error::UnknownCompression(9), NotForUs),
        (Error::UnknownKdf([1; 16]), NotForUs),
        (Error::UnknownInnerStream(9), NotForUs),
        (
            Error::LimitExceeded {
                limit: LimitKind::FileSize,
                value: 2,
                maximum: 1,
            },
            NotForUs,
        ),
        (Error::OutOfMemory, NotForUs),
        (Error::KeyFile(KeyFileProblem::NoKey), NotForUs),
        (Error::NoKey, NotForUs),
        (Error::KeyDoesNotFit, NotForUs),
        (Error::NoRandomNumbers, NotForUs),
        (Error::HeaderNotProven, NotForUs),
        (Error::SaveNotProven, NotForUs),
        (Error::Edit(EditProblem::UnknownObject), NotForUs),
        (Error::WrongKey, AnotherKey),
        (
            Error::KeyComponentMissing(ComponentKind::KeyFile),
            AnotherKey,
        ),
        (
            Error::KeyComponentPending(ComponentKind::KeyFile),
            AnotherKey,
        ),
        (
            Error::Merge(MergeProblem::DifferentDatabases),
            AnotherDatabase,
        ),
        (Error::ConfirmationNeeded(costs()), TooExpensive),
        (Error::Cancelled, Cancelled),
    ];
    all.extend(damages.map(|damage| (Error::Damaged(damage), Damaged)));
    all.extend(parameters.map(|(problem, reason)| {
        let parameter = KdfParameter::Memory;
        (Error::KdfParameter { parameter, problem }, reason)
    }));
    all
}

#[derive(Debug)]
struct Failed {
    error: Error,
    reason: Reason,
    is_from_here: bool,
    capabilities: Capabilities,
    agreed: Agreed,
}

impl Failed {
    fn may_be_replaced(&self) -> bool {
        self.agreed.replace_unreadable && self.capabilities.is_writable
    }
}

/// What the work does with the file at the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Does {
    Nothing,
    SetAside,
    Replace,
}

/// Only a file that nobody can read is ever replaced: at once if it is what has
/// arrived of one from here, and otherwise only if the user has agreed. Every other
/// error leaves the target alone.
#[test]
fn after_every_failure_to_open() {
    let mut cases = Vec::new();
    for (error, reason) in all_errors() {
        for capabilities in all_capabilities() {
            for agreed in all_permissions() {
                cases.extend(BOTH.map(|is_from_here| Failed {
                    error: error.clone(),
                    reason,
                    is_from_here,
                    capabilities,
                    agreed,
                }));
            }
        }
    }
    check(
        &cases,
        &[
            (
                "it has arrived only in part, and the whole is here",
                |it| it.reason == Reason::Damaged && it.is_from_here,
                Does::Replace,
            ),
            (
                "it is damaged, and the user wants a new one",
                |it| it.reason == Reason::Damaged && !it.is_from_here && it.may_be_replaced(),
                Does::SetAside,
            ),
            (
                "it is damaged, and the user has not agreed or nobody can write there",
                |it| it.reason == Reason::Damaged && !it.is_from_here && !it.may_be_replaced(),
                Does::Nothing,
            ),
            (
                "it is not damaged",
                |it| it.reason != Reason::Damaged,
                Does::Nothing,
            ),
        ],
        |case| {
            let opened = Err(&case.error);
            let (is_from_here, capabilities) = (case.is_from_here, case.capabilities);
            match after_open(opened, is_from_here, capabilities, case.agreed, at(NOW)) {
                AfterOpen::SetAside => Does::SetAside,
                AfterOpen::Replace => Does::Replace,
                AfterOpen::Stop(status) => {
                    assert_eq!(status, because_of(&case.error));
                    Does::Nothing
                }
                AfterOpen::Merge => panic!("{case:?}"),
            }
        },
    );
}

#[test]
fn every_error_says_how_the_target_stands() {
    for (error, reason) in all_errors() {
        let expected = match reason {
            Reason::Damaged => Status::Failed(Problem::Unreadable(error.clone())),
            Reason::NotForUs => Status::Failed(Problem::Database(error.clone())),
            Reason::AnotherKey => Status::Confirm(Question::MasterKey),
            Reason::AnotherDatabase => Status::Failed(Problem::OtherDatabase),
            Reason::TooExpensive => Status::Confirm(Question::Cost(costs())),
            Reason::Cancelled => Status::Cancelled,
        };
        assert_eq!(because_of(&error), expected);
    }
}

/// A file that can be read, with the latest change in it.
#[derive(Debug)]
struct Readable {
    latest: Option<Moment>,
    agreed: Agreed,
}

/// One day from now.
const TOMORROW: i64 = NOW + 24 * 60 * 60;

#[test]
fn a_file_from_the_future_waits_for_the_user() {
    let just_after = Moment::new(TOMORROW, 1).unwrap();
    let times = [None, Some(0), Some(NOW), Some(TOMORROW)].map(|time| time.map(at));
    let mut cases = Vec::new();
    for latest in times.into_iter().chain([Some(just_after)]) {
        let agreed = all_permissions().into_iter();
        cases.extend(agreed.map(|agreed| Readable { latest, agreed }));
    }
    fn is_from_the_future(it: &Readable) -> bool {
        it.latest.is_some_and(|latest| latest > at(TOMORROW))
    }
    check(
        &cases,
        &[
            (
                "nothing in it is later than tomorrow at this time",
                |it| !is_from_the_future(it),
                AfterOpen::Merge,
            ),
            (
                "something in it is, and the user knows",
                |it| is_from_the_future(it) && it.agreed.other_clock,
                AfterOpen::Merge,
            ),
            (
                "something in it is",
                |it| is_from_the_future(it) && !it.agreed.other_clock,
                AfterOpen::Stop(Status::Confirm(Question::FromTheFuture {
                    device: at(NOW),
                    change: just_after,
                })),
            ),
        ],
        |case| {
            // Where it comes from makes no difference if it can be read.
            let results = all_capabilities().into_iter().flat_map(|capabilities| {
                let (latest, agreed) = (Ok(case.latest), case.agreed);
                BOTH.map(|is| after_open(latest, is, capabilities, agreed, at(NOW)))
            });
            let results: Vec<_> = results.collect();
            assert!(results.iter().all(|result| *result == results[0]));
            results[0].clone()
        },
    );
}
