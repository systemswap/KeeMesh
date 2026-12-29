//! The errors of the application logic.

use std::io;

use keemesh_platform::files::is_in_use;

/// The result of the application logic.
pub type Result<T, E = Error> = core::result::Result<T, E>;

/// An error of the application logic. The user interface turns it into a text
/// (ARC-06). It never contains a secret, and no path either (SEC-43).
///
/// [`io::ErrorKind::ResourceBusy`] with a file means that another program has it
/// open and does not let anybody else in.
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
                io::ErrorKind::ResourceBusy => "read-in-use",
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
                io::ErrorKind::ResourceBusy => "write-in-use",
                _ => "write-failed",
            },
            Self::Delete(kind) => match kind {
                io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
                    "delete-not-allowed"
                }
                io::ErrorKind::ResourceBusy => "delete-in-use",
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

    /// The error for a file that could not be read.
    #[must_use]
    pub fn read(error: &io::Error) -> Self {
        Self::Read(kind_of(error))
    }

    pub(crate) fn write(error: &io::Error) -> Self {
        Self::Write(kind_of(error))
    }

    pub(crate) fn delete(error: &io::Error) -> Self {
        Self::Delete(kind_of(error))
    }
}

/// The kind of an error of the system. The standard library knows none for a file
/// that another program has open under Windows.
fn kind_of(error: &io::Error) -> io::ErrorKind {
    if is_in_use(error) {
        io::ErrorKind::ResourceBusy
    } else {
        error.kind()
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

#[cfg(test)]
mod tests {
    use super::*;

    /// All that can be done with a file, and the names of its errors.
    type Act = (fn(&io::Error) -> Error, &'static str, &'static str);
    const ACTS: [Act; 3] = [
        (Error::read, "read-in-use", "read-failed"),
        (Error::write, "write-in-use", "write-failed"),
        (Error::delete, "delete-in-use", "delete-failed"),
    ];

    #[test]
    fn a_file_that_another_program_has_open_is_said_to_be_so() {
        for (error, in_use, failed) in ACTS {
            assert_eq!(error(&io::ErrorKind::ResourceBusy.into()).code(), in_use);
            // The numbers of Windows, which mean something else anywhere else.
            for number in [32, 33, 1224] {
                let code = error(&io::Error::from_raw_os_error(number)).code();
                assert_eq!(code == in_use, cfg!(windows), "{number}: {code}");
            }
            assert_eq!(error(&io::ErrorKind::Other.into()).code(), failed);
        }
    }
}
