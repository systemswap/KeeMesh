//! Whether and how a target is written, and what is known after that (SYNC-26,
//! SYNC-26b, SYNC-29b, KDBX-02a).

use std::time::Duration;

use keemesh_sync::{
    decide::{
        AfterCall, Agreed, BeforeWrite, Method, after_error, after_withdrawal, after_write,
        before_write, method_for,
    },
    status::{Problem, Question, Status},
    target::{Attributes, Capabilities, Look, TargetError, Version},
};

use crate::{BOTH, NOTHING_TOLD, all_capabilities, all_permissions, check};

#[derive(Debug)]
struct Write {
    needs_file: bool,
    is_old_format: bool,
    is_working_copy_old_format: bool,
    capabilities: Capabilities,
    agreed: Agreed,
}

impl Write {
    fn is_possible(&self) -> bool {
        self.needs_file && self.capabilities.is_writable
    }

    /// Whether an old file is replaced by one of the newer format without the
    /// knowledge of the user.
    fn is_secret_conversion(&self) -> bool {
        self.is_old_format && !self.is_working_copy_old_format && !self.agreed.conversion
    }
}

#[test]
fn before_every_write() {
    let mut cases = Vec::new();
    for needs_file in BOTH {
        for (is_old_format, is_working_copy_old_format) in BOTH
            .into_iter()
            .flat_map(|one| BOTH.map(|other| (one, other)))
        {
            for capabilities in all_capabilities() {
                cases.extend(all_permissions().into_iter().map(|agreed| Write {
                    needs_file,
                    is_old_format,
                    is_working_copy_old_format,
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
                "the target has everything",
                |it| !it.needs_file,
                BeforeWrite::Nothing,
            ),
            (
                "it lacks something and can only be read",
                |it| it.needs_file && !it.is_possible(),
                BeforeWrite::Stop(Status::ReadOnly),
            ),
            (
                "it lacks something, and its format would change",
                |it| it.is_possible() && it.is_secret_conversion(),
                BeforeWrite::Stop(Status::Confirm(Question::Conversion)),
            ),
            (
                "it lacks something",
                |it| it.is_possible() && !it.is_secret_conversion(),
                BeforeWrite::Write,
            ),
        ],
        |case| {
            before_write(
                case.needs_file,
                case.is_old_format,
                case.is_working_copy_old_format,
                case.capabilities,
                case.agreed,
            )
        },
    );
}

/// What stands at the target before the write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Old {
    NoFile,
    WithoutVersion,
    WeakVersion,
    StrongVersion,
}

#[derive(Debug)]
struct Way {
    old: Old,
    capabilities: Capabilities,
    overwrites_directly: bool,
}

impl Way {
    fn look(&self) -> Option<Look> {
        let is_weak = match self.old {
            Old::NoFile => return None,
            Old::WithoutVersion => None,
            Old::WeakVersion => Some(true),
            Old::StrongVersion => Some(false),
        };
        let version = is_weak.map(|is_weak| Version {
            value: "1".to_owned(),
            is_weak,
        });
        Some(Look {
            attributes: Attributes {
                version,
                ..NOTHING_TOLD.attributes
            },
            clock: None,
        })
    }

    fn can_be_checked(&self) -> bool {
        self.capabilities.checks_versions && matches!(self.old, Old::NoFile | Old::StrongVersion)
    }

    /// The condition can be checked, and a write that breaks off costs nothing, or the
    /// file would be overwritten without a condition otherwise.
    fn is_conditional(&self) -> bool {
        self.can_be_checked() && (self.capabilities.writes_in_place || self.overwrites_directly)
    }
}

/// The safest way that the target offers. Nobody overwrites directly if there is
/// a better way.
#[test]
fn every_way_to_write() {
    use Old::{NoFile, StrongVersion, WeakVersion, WithoutVersion};
    let mut cases = Vec::new();
    for old in [NoFile, WithoutVersion, WeakVersion, StrongVersion] {
        for capabilities in all_capabilities() {
            cases.extend(BOTH.map(|overwrites_directly| Way {
                old,
                capabilities,
                overwrites_directly,
            }));
        }
    }
    check(
        &cases,
        &[
            (
                "the target can check the condition, and the old file is safe",
                Way::is_conditional,
                Method::Conditional,
            ),
            (
                "it cannot, or it keeps the half of a file, and it can rename",
                |it| !it.is_conditional() && !it.overwrites_directly,
                Method::Renaming,
            ),
            (
                "it can do neither",
                |it| !it.is_conditional() && it.overwrites_directly,
                Method::Overwriting,
            ),
        ],
        |case| {
            let look = case.look();
            method_for(look.as_ref(), case.capabilities, case.overwrites_directly)
        },
    );
}

/// How a target stands after an error that ends the work there.
fn stopped(error: TargetError) -> AfterCall {
    AfterCall::Stop(match error {
        TargetError::NotReachable => Status::NotReachable,
        TargetError::Certificate => Status::Confirm(Question::Certificate),
        TargetError::Cancelled => Status::Cancelled,
        other => Status::Failed(Problem::Target(other)),
    })
}

/// Each line is an error, and what follows if it is the answer to a look or a
/// load, to the request that puts the new file in its place, and to the deletion
/// that calls it back. `None` stands for the end of the work.
#[test]
fn after_every_answer() {
    use AfterCall::{Again, ReadBack};
    use TargetError::{
        Busy, Cancelled, CannotRename, Certificate, Changed, Full, Missing, NoFolder, NotAllowed,
        NotReachable, Refused, SignInRefused, TooLarge, Unknown, Unprotected,
    };
    type Follows = Option<AfterCall>;
    let table: [(TargetError, Follows, Follows, Follows); 15] = [
        (NotReachable, None, None, None),
        (Busy(Duration::ZERO), None, None, None),
        (SignInRefused, None, None, None),
        (Certificate, None, None, None),
        (Unprotected, None, None, None),
        (NotAllowed, None, None, None),
        (Full, None, None, None),
        (NoFolder, None, None, None),
        (CannotRename, None, None, None),
        (TooLarge, None, None, None),
        (Cancelled, None, None, None),
        (Refused, None, None, None),
        // Another device was faster.
        (Changed, Some(Again), Some(Again), Some(Again)),
        // What cannot be deleted any more has perhaps been renamed before.
        (Missing, Some(Again), Some(Again), Some(ReadBack)),
        // Nobody knows, so somebody has to look.
        (Unknown, None, Some(ReadBack), Some(ReadBack)),
    ];
    for error in TargetError::ALL {
        let mut lines = table.iter().filter(|line| line.0 == error);
        let (_, asked, written, withdrawn) = lines.next().unwrap();
        let or_stop = |follows: &Follows| follows.clone().unwrap_or_else(|| stopped(error));
        assert_eq!(after_error(error), or_stop(asked), "{error}");
        assert_eq!(after_write(Err(error)), or_stop(written), "{error}");
        assert_eq!(after_withdrawal(Err(error)), or_stop(withdrawn), "{error}");
    }
    // Even a success has to be proven.
    assert_eq!(after_write(Ok(())), ReadBack);
    assert_eq!(after_withdrawal(Ok(())), Again);
}
