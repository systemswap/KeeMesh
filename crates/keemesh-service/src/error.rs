//! The errors of the application logic.

use std::io;

/// The result of the application logic.
pub type Result<T, E = Error> = core::result::Result<T, E>;

/// An error of the application logic. The user interface turns it into a text
/// (ARC-06). It never contains a secret, and no path either (SEC-43).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The core refuses the file, the key or the change.
    Core(keemesh_core::Error),
    /// A file cannot be read.
    Read(io::ErrorKind),
    /// A file cannot be written. The old file is untouched.
    ///
    /// * [`io::ErrorKind::AlreadyExists`]: a new file would have replaced
    ///   another one.
    /// * [`io::ErrorKind::NotFound`]: there is no such folder, for example
    ///   because its drive is not connected any more.
    /// * [`io::ErrorKind::NotADirectory`]: there is a file instead of the
    ///   folder.
    /// * [`io::ErrorKind::InvalidData`]: the medium did not give back what
    ///   was written.
    Write(io::ErrorKind),
    /// A file cannot be deleted. It is where it was.
    Delete(io::ErrorKind),
    /// Another program has changed the file in the meantime, so nothing was
    /// done with it.
    Changed,
    /// The database is locked.
    Locked,
    /// There are changes that are not saved yet.
    NotSaved,
    /// The changes were not saved because the user has discarded them, see
    /// [`crate::Session::discard`]. This is no problem of which to tell.
    Discarded,
    /// The database can only be looked at, see
    /// [`crate::Session::is_read_only`].
    ReadOnly,
    /// The file is of version 3, and the user has not agreed to convert it
    /// (KDBX-02).
    OldFormat,
    /// The place that was chosen for a sync target is the working copy itself,
    /// also over a link (NET-30).
    IsWorkingCopy,
    /// The place that was chosen for the working copy is a sync target. A file
    /// that is missing there is never created without asking (SYNC-32a).
    IsSyncTarget,
    /// The configuration comes from a newer version of the program, which
    /// would lose settings if this one wrote it.
    NewerConfig,
}

impl Error {
    /// A stable name for the user interface to translate. It does not change
    /// when the variants of the enumeration do.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Core(error) => error.code(),
            Self::Read(kind) => match kind {
                io::ErrorKind::NotFound => "read-not-found",
                io::ErrorKind::PermissionDenied => "read-not-allowed",
                io::ErrorKind::IsADirectory | io::ErrorKind::InvalidInput => "read-no-file",
                io::ErrorKind::OutOfMemory => "out-of-memory",
                _ => "read-failed",
            },
            Self::Write(kind) => match kind {
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => "write-not-found",
                io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
                    "write-not-allowed"
                }
                io::ErrorKind::AlreadyExists => "write-exists",
                io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => "write-full",
                io::ErrorKind::InvalidData => "write-not-proven",
                _ => "write-failed",
            },
            Self::Delete(kind) => match kind {
                io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
                    "delete-not-allowed"
                }
                _ => "delete-failed",
            },
            Self::Changed => "file-changed",
            Self::Locked => "locked",
            Self::NotSaved => "not-saved",
            Self::Discarded => "discarded",
            Self::ReadOnly => "read-only",
            Self::OldFormat => "old-format",
            // The same text as for a target that has turned out to be it.
            Self::IsWorkingCopy => crate::sync::TargetState::IsWorkingCopy.code(),
            Self::IsSyncTarget => "is-sync-target",
            Self::NewerConfig => "newer-config",
        }
    }

    pub(crate) fn read(error: &io::Error) -> Self {
        Self::Read(error.kind())
    }

    pub(crate) fn write(error: &io::Error) -> Self {
        Self::Write(error.kind())
    }
}

impl From<keemesh_core::Error> for Error {
    fn from(error: keemesh_core::Error) -> Self {
        Self::Core(error)
    }
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Core(error) => error.fmt(f),
            other => f.write_str(other.code()),
        }
    }
}

impl std::error::Error for Error {}
