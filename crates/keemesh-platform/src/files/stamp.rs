//! Which file stands behind a name, and whether somebody has touched it.

#[cfg(not(windows))]
use std::fs;
use std::{
    fs::{File, Metadata},
    io,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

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
    number: u128,
    /// When the content or the properties were changed. Unlike the time of
    /// the last change of the content, no program sets it back. `None` if the
    /// file system does not note it.
    changed: Option<SystemTime>,
}

impl FileStamp {
    /// The stamp of an open file.
    ///
    /// # Errors
    ///
    /// The errors of the system.
    pub fn of(file: &File) -> io::Result<Self> {
        Ok(Self::with(&file.metadata()?, identity_of(file)?))
    }

    /// The stamp of the file with this name. If the name is a link, it is the
    /// one of the file to which it leads.
    ///
    /// Nobody can keep the caller from looking, also if another program has the
    /// file for itself.
    ///
    /// # Errors
    ///
    /// The errors of the system.
    pub fn at(path: &Path) -> io::Result<Self> {
        #[cfg(windows)]
        return Self::of(&crate::windows::open_for_a_look(path, false)?);
        #[cfg(not(windows))]
        fs::metadata(path).map(|found| Self::with(&found, identity(&found)))
    }

    /// Like [`FileStamp::at`], but the stamp of a link is its own.
    ///
    /// # Errors
    ///
    /// The errors of the system.
    pub fn of_name(path: &Path) -> io::Result<Self> {
        #[cfg(windows)]
        return Self::of(&crate::windows::open_for_a_look(path, true)?);
        #[cfg(not(windows))]
        fs::symlink_metadata(path).map(|found| Self::with(&found, identity(&found)))
    }

    fn with(metadata: &Metadata, identity: Option<Identity>) -> Self {
        Self {
            size: metadata.len(),
            modified: metadata.modified().ok(),
            identity,
        }
    }

    /// Whether the file has no content.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.size == 0
    }

    /// Whether both belong to the same file, whatever has happened to its
    /// content. `None` if the file system does not tell.
    #[must_use]
    pub fn is_same_file(&self, other: &Self) -> Option<bool> {
        let (left, right) = (self.identity.as_ref()?, other.identity.as_ref()?);
        Some((left.device, left.number) == (right.device, right.number))
    }

    /// When the content or the properties were changed, by the clock of whoever
    /// keeps the file. `None` if the file system does not note it.
    #[must_use]
    pub fn changed(&self) -> Option<SystemTime> {
        self.identity.as_ref()?.changed
    }

    /// The number of the file. One that takes its place has another number.
    /// `None` if the file system does not tell.
    ///
    /// It is unique on its device only.
    #[must_use]
    pub fn number(&self) -> Option<u128> {
        let identity = self.identity.as_ref()?;
        // Without the time it is one of the simple file systems, where the place
        // in the folder is the number and a new file can get an old one.
        identity.changed.map(|_| identity.number)
    }
}

/// The number of the device on which a folder lies, or `None` if the file system
/// does not tell.
///
/// An empty folder on which a drive was mounted before has another number than
/// the drive.
///
/// # Errors
///
/// The errors of the system.
pub fn device_of(folder: &Path) -> io::Result<Option<u64>> {
    let stamp = FileStamp::at(folder)?;
    Ok(stamp.identity.map(|identity| identity.device))
}

/// The time at this distance from the beginning of 1970, if there is such a time.
#[cfg(any(unix, windows))]
fn time(seconds: i64, nanoseconds: u32) -> Option<SystemTime> {
    let whole = Duration::from_secs(seconds.unsigned_abs());
    let time = if seconds < 0 {
        UNIX_EPOCH.checked_sub(whole)
    } else {
        UNIX_EPOCH.checked_add(whole)
    };
    time?.checked_add(Duration::from_nanos(nanoseconds.into()))
}

#[cfg(not(windows))]
#[allow(clippy::unnecessary_wraps)]
fn identity_of(file: &File) -> io::Result<Option<Identity>> {
    file.metadata().map(|found| identity(&found))
}

#[cfg(unix)]
#[allow(clippy::unnecessary_wraps)]
fn identity(metadata: &Metadata) -> Option<Identity> {
    use std::os::unix::fs::MetadataExt;
    let rest = u32::try_from(metadata.ctime_nsec()).unwrap_or_default();
    Some(Identity {
        device: metadata.dev(),
        number: metadata.ino().into(),
        changed: time(metadata.ctime(), rest),
    })
}

#[cfg(not(any(unix, windows)))]
fn identity(_: &Metadata) -> Option<Identity> {
    None
}

#[cfg(windows)]
fn identity_of(file: &File) -> io::Result<Option<Identity>> {
    /// Windows counts in steps of 100 nanoseconds from the beginning of 1601.
    const STEPS: i64 = 10_000_000;
    const SECONDS_UNTIL_1970: i64 = 11_644_473_600;
    let found = crate::windows::number_of(file)?;
    Ok(found.map(|found| {
        let rest = u32::try_from(found.changed.rem_euclid(STEPS) * 100).unwrap_or_default();
        let seconds = found.changed.div_euclid(STEPS) - SECONDS_UNTIL_1970;
        Identity {
            device: found.device,
            number: found.file,
            changed: (found.changed != 0).then(|| time(seconds, rest)).flatten(),
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestFolder;
    use std::fs;

    fn stamp(path: &Path) -> FileStamp {
        FileStamp::at(path).unwrap()
    }

    #[test]
    fn a_stamp_changes_with_the_file() {
        let folder = TestFolder::new();
        let path = folder.path().join("file");
        fs::write(&path, "one").unwrap();
        let first = stamp(&path);
        assert_eq!(first, stamp(&path));
        assert_eq!(first, FileStamp::of_name(&path).unwrap());
        assert_eq!(first, FileStamp::of(&File::open(&path).unwrap()).unwrap());

        std::thread::sleep(Duration::from_millis(20));
        fs::write(&path, "two").unwrap();
        let second = stamp(&path);
        assert_ne!(first, second);
        assert_eq!(first.is_same_file(&second), Some(true));
        assert_eq!(first.number(), second.number());
        assert!(first.changed() < second.changed());
        let missing = FileStamp::at(&folder.path().join("missing")).unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
    }

    /// Some programs set the old time after a change.
    #[test]
    fn a_change_with_the_old_size_and_time_is_seen() {
        let folder = TestFolder::new();
        let path = folder.path().join("file");
        fs::write(&path, "one").unwrap();
        let before = stamp(&path);
        std::thread::sleep(Duration::from_millis(20));
        fs::write(&path, "two").unwrap();
        let file = File::options().write(true).open(&path).unwrap();
        file.set_modified(before.modified.unwrap()).unwrap();
        drop(file);
        let after = stamp(&path);
        assert_eq!(before.modified, after.modified);
        assert_eq!(before.size, after.size);
        assert_ne!(before, after);
    }

    #[test]
    fn another_file_with_the_same_name_is_seen() {
        let folder = TestFolder::new();
        let (path, other) = (folder.path().join("file"), folder.path().join("other"));
        fs::write(&path, "one").unwrap();
        fs::write(&other, "one").unwrap();
        let first = stamp(&path);
        fs::rename(&other, &path).unwrap();
        assert_eq!(first.is_same_file(&stamp(&path)), Some(false));
        assert_ne!(first.number(), stamp(&path).number());
    }

    /// The program that has the file for itself is not disturbed either.
    #[cfg(windows)]
    #[test]
    fn a_file_that_nobody_else_may_open_has_a_stamp() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = TestFolder::new();
        let path = folder.path().join("file");
        fs::write(&path, "one").unwrap();
        let before = stamp(&path);
        let alone = File::options().read(true).share_mode(0).open(&path);
        let alone = alone.unwrap();
        assert!(File::open(&path).is_err());
        assert_eq!(stamp(&path), before);
        drop(alone);
    }

    #[test]
    fn the_time_of_a_change_is_the_one_of_the_system() {
        let folder = TestFolder::new();
        let path = folder.path().join("file");
        let hour = Duration::from_secs(3600);
        fs::write(&path, "one").unwrap();
        let old = SystemTime::now() - 2 * hour;
        let file = File::options().write(true).open(&path).unwrap();
        file.set_modified(old).unwrap();
        drop(file);
        let stamp = stamp(&path);
        assert!(stamp.modified.is_some_and(|time| time < old + hour));
        let age = SystemTime::now().duration_since(stamp.changed().unwrap());
        assert!(age.is_ok_and(|age| age < hour));
    }

    /// There a new file can get the number of an old one.
    #[test]
    fn a_file_system_without_the_time_of_a_change_has_no_lasting_numbers() {
        let folder = TestFolder::new();
        let path = folder.path().join("file");
        fs::write(&path, "one").unwrap();
        let mut stamp = stamp(&path);
        assert!(stamp.number().is_some());
        let identity = stamp.identity.as_mut().unwrap();
        identity.changed = None;
        assert_eq!((stamp.number(), stamp.changed()), (None, None));
        // At the same time there is only one file with it.
        assert_eq!(stamp.is_same_file(&stamp.clone()), Some(true));
    }

    #[test]
    fn folders_of_one_drive_have_the_same_device() {
        let folder = TestFolder::new();
        let below = folder.path().join("below");
        fs::create_dir(&below).unwrap();
        let device = device_of(folder.path()).unwrap();
        assert!(device.is_some());
        assert_eq!(device_of(&below).unwrap(), device);
        assert!(device_of(&folder.path().join("missing")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn only_the_name_of_a_link_tells_its_own_stamp() {
        let folder = TestFolder::new();
        let (path, link) = (folder.path().join("file"), folder.path().join("link"));
        fs::write(&path, "one").unwrap();
        std::os::unix::fs::symlink("file", &link).unwrap();
        assert_eq!(stamp(&link), stamp(&path));
        let own = FileStamp::of_name(&link).unwrap();
        assert_eq!(own.is_same_file(&stamp(&path)), Some(false));
    }

    #[test]
    fn times_before_1970_are_times_as_well() {
        let part = Duration::from_millis(500);
        let second = Duration::from_secs(1);
        assert_eq!(time(1, 500_000_000), Some(UNIX_EPOCH + second + part));
        assert_eq!(time(-1, 500_000_000), Some(UNIX_EPOCH - part));
        // Whether there is such a time depends on the system.
        let _ = time(i64::MIN, 0);
        let _ = time(i64::MAX, 999_999_999);
    }
}
