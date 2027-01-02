//! A new file that has no name until it is complete.

use std::{fs::File, io, path::Path};

/// A file in a folder that nobody can find. If the program or the computer ends, the
/// system takes it away: nothing of its content stays in the folder.
///
/// Only Linux has such files, and not for every file system: the network ones and
/// those of memory sticks do not know them.
#[derive(Debug)]
pub struct NamelessFile(File);

impl NamelessFile {
    /// Creates a file that only the user can read and write. `None` if that is not
    /// possible in this folder, whatever the reason is. The caller takes a file with a
    /// name then, and its error says what is wrong.
    #[must_use]
    pub fn create(folder: &Path) -> Option<Self> {
        #[cfg(target_os = "linux")]
        {
            use rustix::fs::{CWD, Mode, OFlags, openat};
            let flags = OFlags::TMPFILE | OFlags::RDWR | OFlags::CLOEXEC;
            let file = openat(CWD, folder, flags, Mode::RUSR | Mode::WUSR).ok()?;
            Some(Self(file.into()))
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = folder;
            None
        }
    }

    /// The open file, to be read and written.
    #[must_use]
    pub fn file(&self) -> &File {
        &self.0
    }

    /// Gives the file a name in its folder. A file that has the name already is never
    /// replaced, also if it appears at the same moment.
    ///
    /// # Errors
    ///
    /// [`io::ErrorKind::AlreadyExists`] if the name is taken. With any other error, this
    /// file cannot get a name here, but another one perhaps can. The file stays without a
    /// name in both cases.
    pub fn place_new(&self, path: &Path) -> io::Result<()> {
        #[cfg(target_os = "linux")]
        {
            use std::os::fd::AsRawFd;

            use rustix::fs::{AtFlags, CWD, linkat};
            // The other way, over the number of the open file alone, is only for the
            // administrator.
            let open = format!("/proc/self/fd/{}", self.0.as_raw_fd());
            Ok(linkat(CWD, open, CWD, path, AtFlags::SYMLINK_FOLLOW)?)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = path;
            Err(io::ErrorKind::Unsupported.into())
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::{
        fs,
        io::Write,
        os::unix::fs::{MetadataExt, PermissionsExt},
    };

    use super::*;
    use crate::testing::{TestFolder, skip};

    fn create(folder: &TestFolder) -> Option<NamelessFile> {
        let file = NamelessFile::create(folder.path());
        if file.is_none() {
            skip("a file without a name", "not in this file system");
        }
        file
    }

    #[test]
    fn nobody_finds_the_file_before_it_has_a_name() {
        let folder = TestFolder::new();
        let Some(file) = create(&folder) else {
            return;
        };
        file.file().write_all(b"a secret").unwrap();
        assert!(folder.names().is_empty());
        let path = folder.path().join("plain.txt");
        file.place_new(&path).unwrap();
        assert_eq!(folder.names(), ["plain.txt"]);
        assert_eq!(fs::read(&path).unwrap(), b"a secret");
        let found = fs::metadata(&path).unwrap();
        assert_eq!(found.permissions().mode() & 0o077, 0);
        assert_eq!(found.nlink(), 1);
    }

    #[test]
    fn a_name_that_is_taken_stays_as_it_is() {
        let folder = TestFolder::new();
        let Some(file) = create(&folder) else {
            return;
        };
        file.file().write_all(b"new").unwrap();
        let path = folder.path().join("taken.txt");
        fs::write(&path, "old").unwrap();
        std::os::unix::fs::symlink("nowhere", folder.path().join("link")).unwrap();
        for name in ["taken.txt", "link"] {
            let error = file.place_new(&folder.path().join(name)).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::AlreadyExists, "{name}");
        }
        assert_eq!(fs::read(&path).unwrap(), b"old");
        drop(file);
        assert_eq!(folder.names(), ["link", "taken.txt"]);
    }

    #[test]
    fn a_folder_that_is_missing_has_no_such_file() {
        let folder = TestFolder::new();
        assert!(NamelessFile::create(&folder.path().join("missing")).is_none());
    }
}
