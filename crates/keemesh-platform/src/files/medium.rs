//! Where a file lies: on which medium, and whether two names mean the same one.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use super::{FileStamp, device_of};

/// Who sets the times of the files in a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Medium {
    /// This device, by its own clock. The medium is part of it or connected to
    /// it.
    ThisDevice,
    /// A server, by a clock of its own. The system passes on what it says.
    Server,
    /// Not known. A program can stand behind such a folder, and it can make up
    /// times and numbers of files as it likes.
    Unknown,
}

/// The medium of a file or folder.
///
/// # Errors
///
/// The errors of the system.
pub fn medium_of(path: &Path) -> io::Result<Medium> {
    #[cfg(target_os = "linux")]
    return Ok(linux::medium(rustix::fs::statfs(path)?.f_type));
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        // A letter that stands for a folder of a server is resolved as well.
        let path = fs::canonicalize(path)?;
        Ok(match path.components().next() {
            Some(Component::Prefix(prefix)) => match prefix.kind() {
                Prefix::VerbatimDisk(_) | Prefix::Disk(_) => Medium::ThisDevice,
                Prefix::VerbatimUNC(..) | Prefix::UNC(..) => Medium::Server,
                _ => Medium::Unknown,
            },
            _ => Medium::Unknown,
        })
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    fs::metadata(path).map(|_| Medium::Unknown)
}

#[cfg(target_os = "linux")]
mod linux {
    use super::Medium;

    /// The numbers of file systems whose times come from the clock of this
    /// device, as in `linux/magic.h` and in the file systems themselves. One that
    /// is missing here is unknown, which is slower but never wrong.
    const OF_THIS_DEVICE: [u32; 14] = [
        0xEF53,      // ext2, ext3, ext4
        0x9123_683E, // Btrfs
        0x5846_5342, // XFS
        0xF2F5_2010, // F2FS
        0xCA45_1A4E, // bcachefs
        0x2FC1_2FC1, // ZFS
        0x3153_464A, // JFS
        0x5265_4973, // ReiserFS
        0x0102_1994, // tmpfs
        0x8584_58F6, // ramfs
        0x794C_7630, // overlayfs
        0x4D44,      // FAT
        0x2011_BAB0, // exFAT
        0x7366_746E, // NTFS
    ];

    const OF_A_SERVER: [u32; 4] = [
        0x6969,      // NFS
        0xFF53_4D42, // SMB 1
        0xFE53_4D42, // SMB 2 and 3
        0x517B,      // SMB, the old module
    ];

    /// The type of the number depends on the processor. All of them have 32 bits.
    pub(super) fn medium(number: impl TryInto<i64>) -> Medium {
        let number = number.try_into().unwrap_or_default();
        let is_in = |list: &[u32]| {
            let mut list = list.iter();
            // On a processor with 32 bits the largest ones are negative.
            list.any(|one| i64::from(*one) == number & i64::from(u32::MAX))
        };
        if is_in(&OF_THIS_DEVICE) {
            Medium::ThisDevice
        } else if is_in(&OF_A_SERVER) {
            Medium::Server
        } else {
            Medium::Unknown
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_number_with_and_without_a_sign_is_the_same() {
            assert_eq!(medium(0xFE53_4D42_u32), Medium::Server);
            assert_eq!(medium(0xFE53_4D42_u32.cast_signed()), Medium::Server);
            assert_eq!(medium(0xFE53_4D42_i64), Medium::Server);
            assert_eq!(medium(0x9123_683E_u32.cast_signed()), Medium::ThisDevice);
            // A program: FUSE.
            assert_eq!(medium(0x6573_5546_i64), Medium::Unknown);
            assert_eq!(medium(0), Medium::Unknown);
        }

        #[test]
        fn no_number_is_in_both_lists() {
            assert!(OF_A_SERVER.iter().all(|one| !OF_THIS_DEVICE.contains(one)));
        }
    }
}

/// The folder where the file system of `folder` begins, for example the one
/// where a drive is mounted. `None` if the platform does not tell.
///
/// Another file system begins elsewhere. So if a drive is not connected, the
/// empty folder that waits for it tells another place than the drive did. In
/// contrast to the number of a device, the place is the same after the next
/// start of the computer.
///
/// # Errors
///
/// The errors of the system.
pub fn mount_point_of(folder: &Path) -> io::Result<Option<PathBuf>> {
    let mut place = fs::canonicalize(folder)?;
    let Some(device) = device_of(&place)? else {
        return Ok(None);
    };
    while let Some(above) = place.parent()
        && device_of(above)? == Some(device)
    {
        place = above.to_owned();
    }
    Ok(Some(place))
}

/// Whether two names stand for the same file, whether they are links, second
/// names or two ways to the same folder. A name for which there is no file is
/// compared as a name.
///
/// Two mounts of the same folder of a server can look like two folders.
///
/// # Errors
///
/// The errors of the system.
pub fn is_same_file(one: &Path, other: &Path) -> io::Result<bool> {
    let is_same = match (stamp(one)?, stamp(other)?) {
        (Some(one), Some(other)) => one.is_same_file(&other),
        (None, None) => None,
        // Only one of them is there.
        _ => Some(false),
    };
    is_same.map_or_else(|| Ok(resolved(one)? == resolved(other)?), Ok)
}

fn stamp(path: &Path) -> io::Result<Option<FileStamp>> {
    missing_is_none(FileStamp::at(path))
}

fn missing_is_none<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(found) => Ok(Some(found)),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

/// The name without links and detours, as far as it exists.
fn resolved(path: &Path) -> io::Result<PathBuf> {
    if let Some(path) = missing_is_none(fs::canonicalize(path))? {
        return Ok(path);
    }
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Ok(path.to_owned());
    };
    let folder = if folder.as_os_str().is_empty() {
        Path::new(".")
    } else {
        folder
    };
    let folder = missing_is_none(fs::canonicalize(folder))?;
    Ok(folder.map_or_else(|| path.to_owned(), |folder| folder.join(name)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestFolder;

    #[test]
    fn the_medium_of_a_missing_file_is_an_error() {
        let folder = TestFolder::new();
        let error = medium_of(&folder.path().join("missing")).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        medium_of(folder.path()).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_file_system_of_the_kernel_has_its_place() {
        let place = |path| mount_point_of(Path::new(path)).unwrap().unwrap();
        assert_eq!(place("/proc/self"), Path::new("/proc"));
        assert_eq!(place("/"), Path::new("/"));
        assert_eq!(medium_of(Path::new("/proc")).unwrap(), Medium::Unknown);
    }

    #[cfg(unix)]
    #[test]
    fn all_folders_of_a_drive_have_the_same_place() {
        let folder = TestFolder::new();
        let below = folder.path().join("one/two");
        fs::create_dir_all(&below).unwrap();
        let place = mount_point_of(folder.path()).unwrap().unwrap();
        assert_eq!(mount_point_of(&below).unwrap().unwrap(), place);
        assert!(fs::canonicalize(&below).unwrap().starts_with(&place));
        assert!(mount_point_of(&below.join("missing")).is_err());
    }

    #[test]
    fn the_same_file_under_other_names() {
        let folder = TestFolder::new();
        let path = |name: &str| folder.path().join(name);
        fs::create_dir(path("sub")).unwrap();
        fs::write(path("file"), "one").unwrap();
        fs::write(path("copy"), "one").unwrap();
        let is_same = |one: &str, other: &str| {
            let result = is_same_file(&path(one), &path(other)).unwrap();
            assert_eq!(is_same_file(&path(other), &path(one)).unwrap(), result);
            result
        };
        assert!(is_same("file", "file"));
        assert!(is_same("file", "sub/../file"));
        assert!(!is_same("file", "copy"));
        assert!(!is_same("file", "sub"));
        // Without files the names count.
        assert!(!is_same("file", "missing"));
        assert!(!is_same("other", "missing"));
        assert!(is_same("missing", "sub/../missing"));
        assert!(is_same("no folder/file", "no folder/file"));
        assert!(!is_same("no folder/file", "file"));
        assert!(!is_same("file/below", "file"));
    }

    #[cfg(unix)]
    #[test]
    fn links_and_second_names_are_the_same_file() {
        use std::os::unix::fs::symlink;
        let folder = TestFolder::new();
        let path = |name: &str| folder.path().join(name);
        fs::create_dir(path("sub")).unwrap();
        fs::write(path("file"), "one").unwrap();
        fs::hard_link(path("file"), path("sub/second")).unwrap();
        symlink("file", path("link")).unwrap();
        symlink("sub", path("folder")).unwrap();
        symlink("missing", path("nowhere")).unwrap();
        for (one, other) in [
            ("file", "link"),
            ("file", "sub/second"),
            ("link", "folder/second"),
            ("sub/missing", "folder/missing"),
        ] {
            assert!(is_same_file(&path(one), &path(other)).unwrap(), "{one}");
        }
        assert!(!is_same_file(&path("nowhere"), &path("file")).unwrap());
    }
}
