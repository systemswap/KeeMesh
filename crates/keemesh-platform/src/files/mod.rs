//! What saving a file needs from the system and the standard library does not
//! offer, or offers on some platforms only.
//!
//! The functions say what a file system can do and fall back to what every
//! one can. The procedure that uses them is part of the application logic.

mod kept_in_sync;
mod medium;
mod rename;
mod rights;

use std::{
    fs::{File, Metadata},
    io,
    path::Path,
    time::SystemTime,
};

pub use kept_in_sync::is_kept_in_sync;
pub use medium::{Medium, is_same_file, medium_of, mount_point_of};
pub use rename::rename_new;
pub use rights::{FileRights, check_writable};

/// Which file was found under a name and when it was last touched. If two
/// stamps are equal, nobody has replaced or changed the file in between.
///
/// This holds as far as the clock of the file system is fine enough: a change
/// of the same length within the same tick, usually a few milliseconds, is
/// not seen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileStamp {
    size: u64,
    modified: Option<SystemTime>,
    identity: Option<Identity>,
}

/// What makes a file on this computer unique.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Identity {
    device: u64,
    number: u64,
    /// When the content or the properties were changed. Unlike the time of
    /// the last change of the content, no program can set it back.
    changed: (i64, i64),
}

impl FileStamp {
    /// The stamp of a file.
    #[must_use]
    pub fn of(metadata: &Metadata) -> Self {
        #[cfg(unix)]
        let identity = {
            use std::os::unix::fs::MetadataExt;
            Some(Identity {
                device: metadata.dev(),
                number: metadata.ino(),
                changed: (metadata.ctime(), metadata.ctime_nsec()),
            })
        };
        #[cfg(not(unix))]
        let identity = None;
        Self {
            size: metadata.len(),
            modified: metadata.modified().ok(),
            identity,
        }
    }

    /// Whether both belong to the same file, whatever has happened to its
    /// content. `None` if the platform does not tell.
    #[must_use]
    pub fn is_same_file(&self, other: &Self) -> Option<bool> {
        let (left, right) = (self.identity.as_ref()?, other.identity.as_ref()?);
        Some((left.device, left.number) == (right.device, right.number))
    }
}

/// The number of the device on which a folder lies, or `None` if the platform
/// does not tell.
///
/// An empty folder on which a drive was mounted before has another number than
/// the drive.
#[must_use]
pub fn device_of(folder: &Metadata) -> Option<u64> {
    #[cfg(unix)]
    return Some(std::os::unix::fs::MetadataExt::dev(folder));
    #[cfg(not(unix))]
    {
        let _ = folder;
        None
    }
}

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
    use std::{fs, time::Duration};

    fn stamp(path: &Path) -> FileStamp {
        FileStamp::of(&fs::metadata(path).unwrap())
    }

    #[test]
    fn a_stamp_changes_with_the_file() {
        let folder = TestFolder::new();
        let path = folder.path().join("file");
        fs::write(&path, "one").unwrap();
        let first = stamp(&path);
        assert_eq!(first, stamp(&path));

        std::thread::sleep(Duration::from_millis(20));
        fs::write(&path, "two").unwrap();
        let second = stamp(&path);
        assert_ne!(first, second);
        assert_ne!(first.is_same_file(&second), Some(false));
    }

    /// Some programs set the old time after a change.
    #[cfg(unix)]
    #[test]
    fn a_change_with_the_old_size_and_time_is_seen() {
        let folder = TestFolder::new();
        let path = folder.path().join("file");
        fs::write(&path, "one").unwrap();
        let before = fs::metadata(&path).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        fs::write(&path, "two").unwrap();
        let file = File::options().write(true).open(&path).unwrap();
        file.set_modified(before.modified().unwrap()).unwrap();
        let after = fs::metadata(&path).unwrap();
        assert_eq!(before.modified().unwrap(), after.modified().unwrap());
        assert_eq!(before.len(), after.len());
        assert_ne!(FileStamp::of(&before), FileStamp::of(&after));
    }

    #[cfg(unix)]
    #[test]
    fn another_file_with_the_same_name_is_seen() {
        let folder = TestFolder::new();
        let (path, other) = (folder.path().join("file"), folder.path().join("other"));
        fs::write(&path, "one").unwrap();
        fs::write(&other, "one").unwrap();
        let first = stamp(&path);
        fs::rename(&other, &path).unwrap();
        assert_eq!(first.is_same_file(&stamp(&path)), Some(false));
    }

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
