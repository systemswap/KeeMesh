//! What an error of the system means for a sync.

use std::io;

use keemesh_sync::target::TargetError;

use crate::storage::shared::NotDone;

/// Why a file could not be looked at or read.
///
/// Whatever is not known here counts as a medium that cannot be reached at the
/// moment: the sync tries again later and nothing is written.
pub(super) fn of_reading(error: &io::Error) -> TargetError {
    use io::ErrorKind as Kind;
    match error.kind() {
        Kind::NotFound => TargetError::Missing,
        // A part of the path is a file.
        Kind::NotADirectory => TargetError::NoFolder,
        Kind::PermissionDenied | Kind::ReadOnlyFilesystem => TargetError::NotAllowed,
        Kind::AlreadyExists => TargetError::Changed,
        Kind::StorageFull | Kind::QuotaExceeded => TargetError::Full,
        Kind::FileTooLarge | Kind::OutOfMemory => TargetError::TooLarge,
        // It is no file, the name is not possible there, links lead in a circle,
        // or the medium has something else than was written.
        Kind::IsADirectory
        | Kind::DirectoryNotEmpty
        | Kind::InvalidInput
        | Kind::InvalidFilename
        | Kind::InvalidData
        | Kind::CrossesDevices
        | Kind::TooManyLinks
        | Kind::Unsupported => TargetError::Refused,
        _ if is_circle(error) => TargetError::Refused,
        _ => TargetError::NotReachable,
    }
}

/// Whether links lead in a circle. The standard library has no stable name for
/// this error.
fn is_circle(error: &io::Error) -> bool {
    const TOO_MANY_LINKS: i32 = 40;
    cfg!(target_os = "linux") && error.raw_os_error() == Some(TOO_MANY_LINKS)
}

/// Why a file could not be changed.
pub(super) fn of_change(error: NotDone) -> TargetError {
    match error {
        NotDone::Unchanged(error) => of_reading(&error),
        NotDone::Unknown => TargetError::Unknown,
    }
}
