//! Giving a file another name.

use std::{fs, io, path::Path};

use windows::{
    Win32::Storage::FileSystem::{
        MOVE_FILE_FLAGS, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    },
    core::PCWSTR,
};

use super::{system_error, wide_path};

/// Gives a file a name that is free. If it is not, the system refuses it in the same
/// step, on every file system. The call returns when the medium has the new name.
///
/// # Errors
///
/// [`io::ErrorKind::AlreadyExists`] if there is something with this name, and the
/// errors of the system.
pub(crate) fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    rename(from, to, MOVEFILE_WRITE_THROUGH)
}

/// Gives a file the name of another one, which it replaces. The call returns when the
/// medium has the change.
///
/// # Errors
///
/// The errors of the system.
pub(crate) fn replace(from: &Path, to: &Path) -> io::Result<()> {
    match rename(from, to, MOVEFILE_WRITE_THROUGH | MOVEFILE_REPLACE_EXISTING) {
        // Somebody may have the old file open. The standard library knows a way to
        // take its name away all the same, if they allow that it is deleted.
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => fs::rename(from, to),
        result => result,
    }
}

/// Never copies: a file that goes to another drive would be incomplete for a while.
fn rename(from: &Path, to: &Path, flags: MOVE_FILE_FLAGS) -> io::Result<()> {
    let (from, to) = (wide_path(from)?, wide_path(to)?);
    // SAFETY: Both texts end with a zero and live until the end of the call.
    #[allow(unsafe_code)]
    unsafe { MoveFileExW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr()), flags) }.map_err(system_error)
}
