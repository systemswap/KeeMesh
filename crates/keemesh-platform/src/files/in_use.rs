//! Files that another program has open at the moment.
//!
//! Windows lets a program refuse everybody else the reading, the writing or the
//! replacing of a file as long as it has the file open. Virus scanners, sync clients
//! and previews do so for a moment with every file that has just changed.

use std::{
    fs::{File, TryLockError},
    io,
    path::Path,
    thread,
    time::Duration,
};

use super::{Medium, medium_of};

/// How often something is tried again, and how long the pause before that is.
/// Together it is one second: whoever scans a file is done by then, and a user does
/// not think yet that nothing happens.
const TRIES: u32 = 10;
const PAUSE: Duration = Duration::from_millis(100);

/// Whether something was refused only because another program has the file open.
/// Nothing has happened then, and the same can succeed a moment later.
#[must_use]
pub fn is_in_use(error: &io::Error) -> bool {
    /// "Sharing violation", "lock violation" and "user mapped file". The standard
    /// library has no name for their kind.
    const OF_WINDOWS: [i32; 3] = [32, 33, 1224];
    error.kind() == io::ErrorKind::ResourceBusy
        || cfg!(windows)
            && error
                .raw_os_error()
                .is_some_and(|number| OF_WINDOWS.contains(&number))
}

/// Does something with a file, and tries it again for a moment as long as another
/// program has the file open.
///
/// Only for what does no harm if the other program has changed the file meanwhile.
///
/// # Errors
///
/// Those of `act`, at the end also that the file [is in use](is_in_use).
pub fn when_free<T>(act: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    when_free_after(|| thread::sleep(PAUSE), act)
}

fn when_free_after<T>(
    mut wait: impl FnMut(),
    mut act: impl FnMut() -> io::Result<T>,
) -> io::Result<T> {
    for _ in 0..TRIES {
        match act() {
            Err(error) if is_in_use(&error) => wait(),
            result => return result,
        }
    }
    act()
}

/// Keeps everybody who asks in this way from replacing or deleting a file, until the
/// result is released. For the time from the look whether a file is still the known one
/// until it has gone: after the claim it is looked at once more.
///
/// It is this program that asks: started twice, by another user or from a helper. Two
/// saves that begin at the same moment also come to their last step at the same
/// moment, because the medium takes both together, and one of them would be lost
/// without a word. Programs of others do not ask, and nothing keeps them away.
///
/// If somebody else has the claim, it is waited for, for a moment. `None` if that takes
/// too long, if there is no such file, and where a claim could do harm: Windows would
/// refuse everybody the reading, and a server the renaming.
#[must_use]
pub fn claim(path: &Path) -> Option<File> {
    if cfg!(windows) || medium_of(path).ok()? != Medium::ThisDevice {
        return None;
    }
    let file = File::open(path).ok()?;
    let lock = || match file.try_lock() {
        Err(TryLockError::WouldBlock) => Err(io::ErrorKind::ResourceBusy.into()),
        Err(TryLockError::Error(error)) => Err(error),
        Ok(()) => Ok(()),
    };
    when_free(lock).ok()?;
    Some(file)
}

/// Opens a file for reading if nobody is about to write into it.
///
/// Windows notes the time of a change only when the writer closes the file, so its
/// properties prove nothing before. Other systems note it at once and never refuse
/// this.
///
/// # Errors
///
/// The errors of the system. The file [is in use](is_in_use) if somebody has it open
/// for writing.
pub fn open_unwritten(path: &Path) -> io::Result<File> {
    #[cfg(windows)]
    return crate::windows::open_unwritten(path);
    #[cfg(not(windows))]
    File::open(path)
}

/// Opens a file whose content is to be overwritten from its beginning on.
///
/// If this is interrupted, the file is damaged. So where the system can tell, it is
/// refused before the first byte if somebody else could get in between.
///
/// # Errors
///
/// The errors of the system. The file [is in use](is_in_use) if another program could
/// write into it or has locked a part of it.
pub fn open_to_overwrite(path: &Path) -> io::Result<File> {
    #[cfg(windows)]
    return crate::windows::open_to_overwrite(path).map_err(|error| match error.kind() {
        // Somebody has a lock.
        io::ErrorKind::WouldBlock => io::ErrorKind::ResourceBusy.into(),
        _ => error,
    });
    #[cfg(not(windows))]
    File::options().read(true).write(true).open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn busy() -> io::Error {
        io::ErrorKind::ResourceBusy.into()
    }

    #[test]
    fn a_file_that_is_free_again_is_no_error() {
        for blocked in [0, 1, TRIES] {
            let (mut waits, mut tries) = (0, 0);
            let result = when_free_after(
                || waits += 1,
                || {
                    tries += 1;
                    if tries > blocked {
                        Ok(tries)
                    } else {
                        Err(busy())
                    }
                },
            );
            assert_eq!(result.unwrap(), blocked + 1);
            assert_eq!(waits, blocked);
        }
    }

    #[test]
    fn a_file_that_is_never_free_is_an_error_after_a_while() {
        let (mut waits, mut tries) = (0, 0);
        let result: io::Result<()> = when_free_after(
            || waits += 1,
            || {
                tries += 1;
                Err(busy())
            },
        );
        assert!(is_in_use(&result.unwrap_err()));
        assert_eq!((waits, tries), (TRIES, TRIES + 1));
    }

    #[test]
    fn any_other_error_ends_it_at_once() {
        let mut tries = 0;
        let result: io::Result<()> = when_free_after(
            || panic!("nobody waits"),
            || {
                tries += 1;
                Err(io::ErrorKind::PermissionDenied.into())
            },
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(tries, 1);
    }

    #[test]
    fn a_number_of_windows_means_it_there_only() {
        for number in [32, 33, 1224] {
            let error = io::Error::from_raw_os_error(number);
            assert_eq!(is_in_use(&error), cfg!(windows), "{number}");
        }
        assert!(!is_in_use(&io::Error::from_raw_os_error(5)));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn only_one_has_a_claim() {
        use crate::testing::TestFolder;

        let folder = TestFolder::new();
        let path = folder.path().join("file");
        assert!(claim(&path).is_none());
        std::fs::write(&path, "content").unwrap();
        let first = claim(&path).unwrap();
        assert!(claim(&path).is_none());
        // Nobody else notices it.
        std::fs::write(&path, "other").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"other");
        drop(first);
        assert!(claim(&path).is_some());
    }

    #[cfg(windows)]
    mod windows {
        use std::{fs, os::windows::fs::OpenOptionsExt};

        use super::*;
        use crate::testing::TestFolder;

        const READ: u32 = 1;
        const EVERYTHING: u32 = 7;

        fn example() -> (TestFolder, std::path::PathBuf) {
            let folder = TestFolder::new();
            let path = folder.path().join("file");
            fs::write(&path, "content").unwrap();
            (folder, path)
        }

        #[test]
        fn a_file_that_somebody_writes_is_in_use() {
            let (_folder, path) = example();
            drop(open_unwritten(&path).unwrap());
            let mut writer = File::options();
            let writer = writer.append(true).share_mode(EVERYTHING).open(&path);
            let writer = writer.unwrap();
            assert!(is_in_use(&open_unwritten(&path).unwrap_err()));
            assert!(is_in_use(&open_to_overwrite(&path).unwrap_err()));
            drop(writer);
            // A reader does no harm.
            let _reader = File::open(&path).unwrap();
            drop(open_unwritten(&path).unwrap());
            drop(open_to_overwrite(&path).unwrap());
        }

        #[test]
        fn nobody_writes_into_a_file_that_is_overwritten() {
            let (_folder, path) = example();
            let file = open_to_overwrite(&path).unwrap();
            assert!(is_in_use(&fs::write(&path, "other").unwrap_err()));
            // It can be read, to see whether everything has arrived.
            assert_eq!(fs::read(&path).unwrap(), b"content");
            drop(file);
        }

        #[test]
        fn a_locked_part_is_noticed_before_the_first_byte() {
            let (_folder, path) = example();
            let reader = File::options().read(true).share_mode(READ | 2).open(&path);
            let reader = reader.unwrap();
            reader.lock_shared().unwrap();
            assert!(is_in_use(&open_to_overwrite(&path).unwrap_err()));
            drop(reader);
            drop(open_to_overwrite(&path).unwrap());
        }
    }
}
