//! What saving a file needs from the system and the standard library does not
//! offer, or offers on some platforms only.
//!
//! The functions say what a file system can do and fall back to what every
//! one can. The procedure that uses them is part of the application logic.

mod in_use;
mod kept_in_sync;
mod medium;
mod rename;
mod rights;
mod stamp;

use std::{fs::File, io, path::Path};

pub use in_use::{is_in_use, open_to_overwrite, open_unwritten, when_free};
pub use kept_in_sync::is_kept_in_sync;
pub use medium::{Medium, is_same_file, medium_of, mount_point_of};
pub use rename::{rename_new, replace_file};
pub use rights::{FileRights, check_writable};
pub use stamp::{FileStamp, device_of};

/// Makes the names in a folder permanent. Without it, a file that was just
/// renamed can have its old name again after a power failure.
///
/// A file system that cannot do this for folders is no error: it has other
/// means or none.
///
/// # Errors
///
/// The medium has reported an error.
pub fn sync_folder(folder: &Path) -> io::Result<()> {
    // Elsewhere a folder cannot be opened as a file.
    #[cfg(unix)]
    return match File::open(folder)?.sync_all() {
        Err(error) if is_not_supported(&error) => Ok(()),
        result => result,
    };
    #[cfg(not(unix))]
    {
        let _ = folder;
        Ok(())
    }
}

/// Asks the system to forget what it keeps of the content of a file, so that
/// the next reading comes from the medium. Best effort.
pub fn forget_cached(file: &File) {
    #[cfg(target_os = "linux")]
    let _ = rustix::fs::fadvise(file, 0, None, rustix::fs::Advice::DontNeed);
    #[cfg(not(target_os = "linux"))]
    let _ = file;
}

/// Whether the file system does not know an operation, in contrast to an
/// operation that has failed.
fn is_not_supported(error: &io::Error) -> bool {
    // A call with valid arguments is "invalid" for a file system that does
    // not implement it.
    matches!(
        error.kind(),
        io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestFolder;
    use std::fs;

    #[test]
    fn a_folder_can_be_made_permanent() {
        let folder = TestFolder::new();
        sync_folder(folder.path()).unwrap();
        #[cfg(unix)]
        assert!(sync_folder(&folder.path().join("missing")).is_err());
    }

    #[test]
    fn a_forgotten_file_keeps_its_content() {
        let folder = TestFolder::new();
        let path = folder.path().join("file");
        fs::write(&path, vec![7; 100_000]).unwrap();
        // Windows writes to the medium only what may be written.
        let file = File::options().append(true).open(&path).unwrap();
        file.sync_all().unwrap();
        forget_cached(&file);
        assert_eq!(fs::read(&path).unwrap(), vec![7; 100_000]);
    }
}
