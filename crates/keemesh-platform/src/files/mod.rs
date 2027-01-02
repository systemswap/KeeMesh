//! What saving a file needs from the system and the standard library does not
//! offer, or offers on some platforms only.
//!
//! The functions say what a file system can do and fall back to what every
//! one can. The procedure that uses them is part of the application logic.

mod folder;
mod in_use;
mod kept_in_sync;
mod lock_file;
mod medium;
mod nameless;
mod rename;
mod rights;
mod stamp;

use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
};

pub use folder::create_private_folder;
pub use in_use::{claim, is_in_use, open_to_overwrite, open_unwritten, when_free};
pub use kept_in_sync::is_kept_in_sync;
pub use lock_file::LockFile;
pub use medium::{Medium, is_same_file, medium_of, mount_point_of};
pub use nameless::NamelessFile;
pub use rename::{rename_new, replace_file};
pub use rights::{FileRights, check_writable, is_of_user};
pub use stamp::{FileStamp, device_of};

/// Makes the names in a folder permanent. Without it, a file that was just
/// renamed can have its old name again after a power failure.
///
/// A file system that cannot do this for folders is no error: it has other
/// means or none.
///
/// # Errors
///
/// The medium has reported an error, or there is no such folder.
pub fn sync_folder(folder: &Path) -> io::Result<()> {
    #[cfg(windows)]
    return crate::windows::sync_folder(folder);
    #[cfg(not(windows))]
    match File::open(folder)?.sync_all() {
        Err(error) if is_not_supported(&error) => Ok(()),
        result => result,
    }
}

/// The content of a file from the beginning on, as the medium has it and not what the
/// system keeps of it in memory. What was just written proves nothing otherwise.
///
/// Best effort: not every system and every file system can do it.
pub fn from_medium(file: &File) -> impl io::Read + '_ {
    #[cfg(windows)]
    return crate::windows::FromMedium::new(file);
    #[cfg(not(windows))]
    {
        #[cfg(target_os = "linux")]
        let _ = rustix::fs::fadvise(file, 0, None, rustix::fs::Advice::DontNeed);
        file
    }
}

/// The path of an existing file or folder without links and detours, as it can be
/// shown to the user.
///
/// # Errors
///
/// The errors of the system.
pub fn real_path(path: &Path) -> io::Result<PathBuf> {
    let real = path.canonicalize()?;
    #[cfg(windows)]
    return Ok(crate::windows::without_prefix(real));
    #[cfg(not(windows))]
    Ok(real)
}

/// Whether the file system does not know an operation, in contrast to an
/// operation that has failed.
fn is_not_supported(error: &io::Error) -> bool {
    /// "Invalid function" and "not supported", for which the standard library has no
    /// kind.
    const OF_WINDOWS: [i32; 2] = [1, 50];
    if cfg!(windows)
        && error
            .raw_os_error()
            .is_some_and(|number| OF_WINDOWS.contains(&number))
    {
        return true;
    }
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
    use std::{
        fs,
        io::{Read, Write},
    };

    #[test]
    fn a_folder_can_be_made_permanent() {
        let folder = TestFolder::new();
        sync_folder(folder.path()).unwrap();
        assert!(sync_folder(&folder.path().join("missing")).is_err());
    }

    #[test]
    fn the_medium_has_what_was_written() {
        let folder = TestFolder::new();
        let path = folder.path().join("file");
        let mut file = File::create(&path).unwrap();
        file.write_all(&[7; 100_000]).unwrap();
        file.sync_all().unwrap();
        // Also as long as somebody has it open for writing.
        let mut content = Vec::new();
        let written = File::open(&path).unwrap();
        from_medium(&written).read_to_end(&mut content).unwrap();
        assert_eq!(content, vec![7; 100_000]);
    }

    #[test]
    fn a_real_path_has_no_detours() {
        let folder = TestFolder::new();
        let real = real_path(folder.path()).unwrap();
        assert!(!real.to_str().unwrap().starts_with(r"\\?\"));
        fs::create_dir(folder.path().join("a")).unwrap();
        let detour = folder.path().join("a").join("..");
        assert_eq!(real_path(&detour).unwrap(), real);
        assert!(real_path(&folder.path().join("missing")).is_err());
    }
}
