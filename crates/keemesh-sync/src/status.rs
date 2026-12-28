//! How a target stands after a sync (SYNC-30).

use keemesh_core::{Error, kdbx::Cost};

use crate::target::{Moment, TargetError};

/// How a target stands.
///
/// Some states that the user sees are not here, because nothing is tried then:
/// there is no target, no rule allows the network, or a permission of the
/// system is missing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Everything is at the target, and everything from there is here. This was
    /// proven, not assumed.
    Synced,
    /// The working copy has changes that are not at the target yet.
    Pending,
    /// The same, and the database has to be unlocked for the rest (SYNC-07).
    Locked,
    /// The target does not answer.
    NotReachable,
    /// The file that was at the target is gone. It is not created again without
    /// asking (SYNC-32a).
    Missing,
    /// Changes are taken from the target, but it cannot be written.
    ReadOnly,
    /// The user has to agree first.
    Confirm(Question),
    /// An error. Neither the working copy nor what is known of the target has
    /// changed because of it.
    Failed(Problem),
    /// The user has cancelled the sync.
    Cancelled,
}

/// What the user has to agree to or to enter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Question {
    /// The clocks differ so much that the wrong side would win (SYNC-24).
    Clocks {
        /// The time of this device.
        device: Moment,
        /// The time of the target.
        target: Moment,
    },
    /// The file has changes from the future (SYNC-24).
    FromTheFuture {
        /// The time of this device.
        device: Moment,
        /// The latest change in the file.
        change: Moment,
    },
    /// The certificate of the server (NET-13b, NET-14).
    Certificate,
    /// The key derivation of the file is expensive (KDBX-07).
    Cost(Vec<Cost>),
    /// The file has another master key (PW-10).
    MasterKey,
    /// The file is of KDBX 3.1 and would be replaced by a newer one (KDBX-02a).
    Conversion,
}

/// What went wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// The target refuses something.
    Target(TargetError),
    /// The file at the target is damaged. It is never overwritten without asking
    /// (SYNC-29a).
    Unreadable(Error),
    /// The file is another database (SYNC-15).
    OtherDatabase,
    /// The file is not damaged, but it cannot be opened or merged.
    Database(Error),
    /// The working copy could not be read or written.
    WorkingCopy,
    /// After writing, the target did not give back what was sent (SYNC-27).
    NotVerified,
    /// Other devices write so often that there was no time between them.
    TooManyChanges,
}

impl Status {
    /// A stable name for the user interface to translate (ARC-06).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Synced => "synced",
            Self::Pending => "pending",
            Self::Locked => "locked",
            Self::NotReachable => TargetError::NotReachable.code(),
            Self::Missing => TargetError::Missing.code(),
            Self::ReadOnly => "target-read-only",
            Self::Confirm(question) => question.code(),
            Self::Failed(problem) => problem.code(),
            Self::Cancelled => TargetError::Cancelled.code(),
        }
    }
}

impl Question {
    /// See [`Status::code`].
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Clocks { .. } => "confirm-clocks",
            Self::FromTheFuture { .. } => "confirm-future",
            Self::Certificate => TargetError::Certificate.code(),
            Self::Cost(_) => "confirm-cost",
            Self::MasterKey => "confirm-master-key",
            Self::Conversion => "confirm-conversion",
        }
    }
}

impl Problem {
    /// See [`Status::code`].
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Target(error) => error.code(),
            Self::Unreadable(_) => "target-unreadable",
            Self::OtherDatabase => "target-other-database",
            Self::Database(error) => error.code(),
            Self::WorkingCopy => "working-copy",
            Self::NotVerified => "target-not-verified",
            Self::TooManyChanges => "target-too-many-changes",
        }
    }
}
