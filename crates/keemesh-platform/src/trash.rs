//! The trash of the desktop.

use std::{fs::File, io, path::Path};

use crate::AppPaths;

/// Takes files that the user does not want any more and can give them back.
pub trait Trash: Send + Sync {
    /// Moves a file to the trash. Waits for the desktop, so it is called in a
    /// thread of its own.
    ///
    /// `path` is the name of the file and `file` the same one, open for
    /// reading and writing: some systems want to have the name and others the
    /// open file, as a proof that the caller may delete it.
    ///
    /// # Errors
    ///
    /// There is no trash, or it does not take this file, for example because
    /// it lies on a drive without one. The file is where it was. If the desktop
    /// does not answer in time, it may still take the file later.
    fn take(&self, path: &Path, file: &File) -> io::Result<()>;
}

/// The trash of the system. `offset_at` says how many seconds the local time is
/// ahead of UTC at a point in time, for the note when a file was deleted.
#[must_use]
pub fn system_trash(paths: &AppPaths, offset_at: fn(i64) -> i32) -> Box<dyn Trash> {
    #[cfg(target_os = "linux")]
    return Box::new(crate::linux::SystemTrash::new(paths, offset_at));
    #[cfg(not(target_os = "linux"))]
    let _ = (paths, offset_at);
    #[cfg(windows)]
    return Box::new(crate::windows::RecycleBin);
    #[cfg(not(any(target_os = "linux", windows)))]
    Box::new(NoTrash)
}

/// Stands in on a platform without an implementation.
#[cfg(not(any(target_os = "linux", windows)))]
struct NoTrash;

#[cfg(not(any(target_os = "linux", windows)))]
impl Trash for NoTrash {
    fn take(&self, _: &Path, _: &File) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}
