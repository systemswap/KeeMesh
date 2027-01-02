//! A lock that stands for something else than its own file.

use std::{
    fs::{File, TryLockError},
    io,
    path::Path,
    thread,
    time::{Duration, Instant},
};

use super::{create_private_folder, is_in_use};

/// A locked file that is there only for its lock, which stands for a whole folder or for
/// a file that is replaced whenever it is written.
///
/// The system takes the lock away when the program ends, however that happens, so there is
/// never one that is left over. The file itself stays: if it was removed, two programs
/// could each lock a file of their own under the same name.
#[derive(Debug)]
pub struct LockFile(File);

/// Until the next attempt to get a lock.
const PAUSE: Duration = Duration::from_millis(10);

impl LockFile {
    /// Locks the file at once or not at all. It is created, and its folder with it, if it
    /// does not exist.
    ///
    /// # Errors
    ///
    /// * [In use](super::is_in_use): somebody else has the lock,
    /// * others: there can be no lock, because the file cannot be written or the file
    ///   system knows none.
    pub fn lock(path: &Path) -> io::Result<Self> {
        if let Some(folder) = path.parent() {
            create_private_folder(folder)?;
        }
        let mut options = File::options();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options.open(path)?;
        match file.try_lock() {
            Ok(()) => Ok(Self(file)),
            Err(TryLockError::WouldBlock) => Err(io::ErrorKind::ResourceBusy.into()),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    /// Locks the file as [`LockFile::lock`], and waits for somebody else who has the lock,
    /// but not longer than this.
    ///
    /// # Errors
    ///
    /// Those of [`LockFile::lock`].
    pub fn wait_for(path: &Path, patience: Duration) -> io::Result<Self> {
        let until = Instant::now() + patience;
        loop {
            match Self::lock(path) {
                Err(error) if is_in_use(&error) && Instant::now() < until => thread::sleep(PAUSE),
                result => return result,
            }
        }
    }
}

impl Drop for LockFile {
    fn drop(&mut self) {
        // The end of the file would do it as well, but only when no copy of it is left in
        // a process that is just being started.
        let _ = self.0.unlock();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{files::is_in_use, testing::TestFolder};

    #[test]
    fn only_one_has_the_lock() {
        let folder = TestFolder::new();
        let path = folder.path().join("new").join("lock");
        let first = LockFile::lock(&path).unwrap();
        assert!(is_in_use(&LockFile::lock(&path).unwrap_err()));
        drop(first);
        let second = LockFile::lock(&path).unwrap();
        assert!(is_in_use(&LockFile::lock(&path).unwrap_err()));
        drop(second);
        assert!(path.is_file(), "it stays for the next one");
    }

    #[test]
    fn who_waits_gets_the_lock_when_it_is_free() {
        let folder = TestFolder::new();
        let path = folder.path().join("lock");
        let first = LockFile::lock(&path).unwrap();
        let short = LockFile::wait_for(&path, Duration::from_millis(50));
        assert!(is_in_use(&short.unwrap_err()));
        std::thread::scope(|scope| {
            let second = scope.spawn(|| LockFile::wait_for(&path, Duration::from_secs(300)));
            drop(first);
            second.join().unwrap().unwrap();
        });
    }

    #[test]
    fn what_cannot_be_locked_is_another_error() {
        let folder = TestFolder::new();
        std::fs::write(folder.path().join("file"), "text").unwrap();
        for wrong in [
            folder.path().join("file").join("lock"),
            folder.path().into(),
        ] {
            assert!(!is_in_use(&LockFile::lock(&wrong).unwrap_err()));
        }
    }

    #[test]
    #[cfg(unix)]
    fn only_the_user_can_open_it() {
        use std::os::unix::fs::PermissionsExt;

        let folder = TestFolder::new();
        let path = folder.path().join("new").join("lock");
        let _lock = LockFile::lock(&path).unwrap();
        for (path, expected) in [(path.parent().unwrap(), 0o700), (&path, 0o600)] {
            let mode = std::fs::metadata(path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, expected);
        }
    }
}
