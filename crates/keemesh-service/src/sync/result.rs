//! What a sync has done, for the user and for the next one (SYNC-29, SYNC-30).

use std::{path::PathBuf, sync::Arc, time::Duration};

use keemesh_sync::{
    fingerprint::{Checksum, Known},
    status::{Problem, Status},
    summary::Summary,
    target::TargetError,
};

use super::TargetId;
use crate::{Error, JobControl, SaveReport};

/// How a target stands after a sync (SYNC-30).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TargetState {
    /// It was asked, or it did not need to be.
    Asked(Status),
    /// No rule allows it in the present network, so nothing was tried.
    NoTrustedNetwork,
    /// The place of the target is the working copy itself, also over a link
    /// (NET-30). Nothing was done with it. The user has to choose another place.
    IsWorkingCopy,
    /// The password for the server is not known: it was not to be kept, or the
    /// system does not give it (CFG-02). Nothing was sent. The user has to enter
    /// it.
    NoPassword,
    /// The connection to the target is not encrypted, and the user has not agreed
    /// to that (NET-11). Nothing was sent.
    NotAgreed,
}

/// What helps a target that is not in sync (SYNC-08).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FollowUp {
    /// Nothing, or something that the program notices itself, such as another
    /// network.
    Nothing,
    /// Only the user can help. The same attempt would end in the same way or do
    /// harm: a server blocks a device after a few refused logins (NET-24).
    User,
    /// Another attempt later.
    Retry,
}

impl TargetState {
    /// A stable name for the user interface to translate (ARC-06).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Asked(status) => status.code(),
            Self::NoTrustedNetwork => "target-no-trusted-network",
            Self::IsWorkingCopy => "target-is-working-copy",
            Self::NoPassword => "target-no-password",
            Self::NotAgreed => TargetError::Unprotected.code(),
        }
    }

    /// What helps.
    #[must_use]
    pub fn follow_up(&self) -> FollowUp {
        match self {
            Self::Asked(status) => after(status),
            Self::NoTrustedNetwork => FollowUp::Nothing,
            Self::IsWorkingCopy | Self::NoPassword | Self::NotAgreed => FollowUp::User,
        }
    }

    /// How long the target wants to be left alone (NET-18).
    #[must_use]
    pub fn wait(&self) -> Option<Duration> {
        match self {
            Self::Asked(Status::Failed(Problem::Target(TargetError::Busy(wait)))) => Some(*wait),
            _ => None,
        }
    }
}

fn after(status: &Status) -> FollowUp {
    match status {
        Status::Synced | Status::ReadOnly | Status::Cancelled => FollowUp::Nothing,
        Status::Pending | Status::NotReachable => FollowUp::Retry,
        Status::Locked | Status::Missing | Status::Confirm(_) => FollowUp::User,
        Status::Failed(problem) => match problem {
            Problem::Target(error) => match error {
                TargetError::SignInRefused
                | TargetError::Certificate
                | TargetError::Unprotected
                | TargetError::CannotRename
                | TargetError::TooLarge => FollowUp::User,
                TargetError::NotReachable
                | TargetError::Busy(_)
                | TargetError::NotAllowed
                | TargetError::Full
                | TargetError::Missing
                | TargetError::NoFolder
                | TargetError::Changed
                | TargetError::Cancelled
                | TargetError::Unknown
                | TargetError::Refused => FollowUp::Retry,
            },
            Problem::WorkingCopy | Problem::NotVerified | Problem::TooManyChanges => {
                FollowUp::Retry
            }
            // The file is the same one the next time, and so is the answer.
            Problem::Unreadable(_) | Problem::OtherDatabase | Problem::Database(_) => {
                FollowUp::User
            }
        },
    }
}

/// What a sync has done with one target.
#[derive(Debug, Clone)]
pub struct TargetResult {
    /// Which one.
    pub id: TargetId,
    /// How it stands.
    pub state: TargetState,
    /// Whether it has got a new file.
    pub has_written: bool,
    /// Whether another device can have replaced this file at the same moment
    /// without anybody noticing, because the target checks no versions. A look
    /// a little later finds out (SYNC-27a).
    pub needs_look: bool,
    pub(crate) known: Known,
    pub(crate) mount_point: Option<PathBuf>,
}

/// What a sync has done.
#[derive(Debug, Clone)]
pub struct SyncResult {
    /// One result for every target of the job, in their order.
    pub targets: Vec<TargetResult>,
    /// What is different in the open database, whether it came from a target or
    /// from another program that has changed the working copy (DB-09). It is
    /// right even if every target has failed.
    pub summary: Summary,
    /// What became of the working copy, or `None` if it did not have to be
    /// written. [`SaveReport::Recreated`] is worth a message.
    pub saved: Option<SaveReport>,
    /// Why the working copy could not be read or saved. The targets have
    /// [`Problem::WorkingCopy`] then. What was merged is in memory, and nothing
    /// was sent.
    pub problem: Option<Error>,
    /// The working copy as it was at the end.
    pub(crate) working_copy: Option<Checksum>,
}

impl SyncResult {
    /// What helps, if anything has failed. Another attempt comes first: the user
    /// sees every state, and one target must not keep the others waiting.
    #[must_use]
    pub fn follow_up(&self) -> FollowUp {
        match &self.problem {
            Some(Error::Read(_) | Error::Write(_) | Error::Changed) => return FollowUp::Retry,
            // The file and the key are the same the next time.
            Some(_) => return FollowUp::User,
            None => {}
        }
        let all = self.targets.iter().map(|target| target.state.follow_up());
        all.max().unwrap_or(FollowUp::Nothing)
    }

    /// The longest time for which a target wants to be left alone (NET-18).
    #[must_use]
    pub fn wait(&self) -> Option<Duration> {
        self.targets.iter().filter_map(|it| it.state.wait()).max()
    }
}

/// The end of a [`super::SyncJob`], for [`crate::Session::synced`].
#[derive(Debug)]
pub struct SyncDone {
    pub(crate) sync: Arc<JobControl>,
    pub(crate) result: SyncResult,
}

#[cfg(test)]
mod tests {
    use keemesh_core::kdbx::Cost;
    use keemesh_sync::{status::Question, target::Moment};

    use super::*;

    #[test]
    fn only_what_can_go_away_by_itself_is_tried_again() {
        let moment = Moment::from_seconds(0);
        let retry = [
            Status::Pending,
            Status::NotReachable,
            Status::Failed(Problem::WorkingCopy),
            Status::Failed(Problem::NotVerified),
            Status::Failed(Problem::TooManyChanges),
            Status::Failed(Problem::Target(TargetError::Full)),
            Status::Failed(Problem::Target(TargetError::Unknown)),
            Status::Failed(Problem::Target(TargetError::NoFolder)),
            Status::Failed(Problem::Target(TargetError::Busy(Duration::ZERO))),
        ];
        let user = [
            Status::Missing,
            Status::Locked,
            Status::Confirm(Question::Clocks {
                device: moment,
                target: moment,
            }),
            Status::Confirm(Question::MasterKey),
            Status::Confirm(Question::Cost(Vec::<Cost>::new())),
            Status::Confirm(Question::Conversion),
            Status::Failed(Problem::Target(TargetError::SignInRefused)),
            Status::Failed(Problem::Target(TargetError::Certificate)),
            Status::Failed(Problem::Target(TargetError::Unprotected)),
            Status::Failed(Problem::Target(TargetError::CannotRename)),
            Status::Failed(Problem::Unreadable(keemesh_core::Error::WrongKey)),
            Status::Failed(Problem::OtherDatabase),
        ];
        let nothing = [Status::Synced, Status::ReadOnly, Status::Cancelled];
        for (list, expected) in [
            (&retry[..], FollowUp::Retry),
            (&user[..], FollowUp::User),
            (&nothing[..], FollowUp::Nothing),
        ] {
            for status in list {
                let state = TargetState::Asked(status.clone());
                assert_eq!(state.follow_up(), expected, "{status:?}");
                assert_eq!(state.code(), status.code());
            }
        }
    }
}
