//! Renaming without replacing.

use std::{
    fs::{self, File},
    io,
    path::Path,
};

use super::{FileStamp, is_not_supported, when_free};

/// Gives a file another name in the same folder or file system, but never the
/// name of a file that exists, also if it appears at the same moment.
///
/// Another program that has the file open is waited for, for a moment.
///
/// # Errors
///
/// [`io::ErrorKind::AlreadyExists`] if there is something with this name, even
/// a link that leads nowhere, and everything that can go wrong with renaming.
/// The file has its old name in this case.
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    // The first way that the file system knows decides. All of them refuse a
    // name that is taken.
    for rename in [in_one_step, by_second_name, by_placeholder] {
        match when_free(|| rename(from, to)) {
            Err(error) if is_not_supported(&error) => {}
            result => return result,
        }
    }
    Err(io::ErrorKind::Unsupported.into())
}

/// Gives a file the name of another one in the same folder or file system, in one
/// step. The other one is replaced if it is there. After an error both are as before.
///
/// This does not wait: if another program has one of them open, it can be changing
/// it, and the caller has to look again whether it may still be replaced.
///
/// # Errors
///
/// Everything that can go wrong with renaming. A file [is in use](super::is_in_use) if
/// another program has it open and the system does not replace it because of that.
pub fn replace_file(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(windows)]
    return crate::windows::replace(from, to).map_err(|error| {
        // Windows does not say which file it means, and for the replaced one not
        // even that this is the reason. Who may write the file and add one to the
        // folder has the rights for it, so somebody has it open.
        let is_open = || {
            to.is_file()
                && super::check_writable(to).is_ok()
                && to
                    .parent()
                    .is_some_and(|it| super::check_writable(it).is_ok())
        };
        if error.kind() == io::ErrorKind::PermissionDenied && is_open() {
            io::ErrorKind::ResourceBusy.into()
        } else {
            error
        }
    });
    #[cfg(not(windows))]
    fs::rename(from, to)
}

/// The system does it. Not every file system can; network file systems often
/// cannot.
fn in_one_step(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        Ok(renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?)
    }
    #[cfg(windows)]
    return crate::windows::rename_new(from, to);
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = (from, to);
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// Gives the file a second name and takes the first one away. The simple file
/// systems of memory sticks have no second names.
fn by_second_name(from: &Path, to: &Path) -> io::Result<()> {
    fs::hard_link(from, to).map_err(|error| match error.kind() {
        // What Linux says for a file system without second names.
        io::ErrorKind::PermissionDenied | io::ErrorKind::TooManyLinks => {
            io::ErrorKind::Unsupported.into()
        }
        _ => error,
    })?;
    // The file has its new name. If the old one cannot be removed, it is a
    // second name for the same file and does no harm.
    let _ = fs::remove_file(from);
    Ok(())
}

/// Reserves the name with an empty file and replaces that one.
fn by_placeholder(from: &Path, to: &Path) -> io::Result<()> {
    let placeholder = Placeholder::new(to)?;
    let result = placeholder.replace(from, to);
    if result.is_err() && placeholder.is_still(to) {
        let _ = fs::remove_file(to);
    }
    result
}

/// An empty file that holds a name free.
struct Placeholder {
    stamp: FileStamp,
    /// As long as it is open, no other file gets its number. Windows does not
    /// replace a file that is open, but it does not use a number again soon.
    _open: Option<File>,
}

impl Placeholder {
    fn new(name: &Path) -> io::Result<Self> {
        let file = File::create_new(name)?;
        Ok(Self {
            stamp: FileStamp::of(&file)?,
            _open: cfg!(unix).then_some(file),
        })
    }

    fn replace(&self, from: &Path, to: &Path) -> io::Result<()> {
        if !self.is_still(to) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        replace_file(from, to)
    }

    /// Whether the name still stands for this empty file.
    fn is_still(&self, name: &Path) -> bool {
        FileStamp::of_name(name)
            .is_ok_and(|found| found.is_empty() && self.stamp.is_same_file(&found) != Some(false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestFolder;

    type Way = fn(&Path, &Path) -> io::Result<()>;

    fn ways() -> Vec<Way> {
        let mut ways: Vec<Way> = vec![rename_new, by_second_name, by_placeholder];
        if cfg!(any(target_os = "linux", windows)) {
            ways.push(in_one_step);
        }
        ways
    }

    #[test]
    fn every_way_renames() {
        for rename in ways() {
            let folder = TestFolder::new();
            let (from, to) = (folder.path().join("from"), folder.path().join("to"));
            fs::write(&from, "new").unwrap();
            rename(&from, &to).unwrap();
            assert_eq!(fs::read(&to).unwrap(), b"new");
            assert_eq!(folder.names(), ["to"]);
        }
    }

    #[test]
    fn no_way_replaces_a_file() {
        for rename in ways() {
            let folder = TestFolder::new();
            let (from, to) = (folder.path().join("from"), folder.path().join("to"));
            fs::write(&from, "new").unwrap();
            // An empty file counts as well.
            for old in ["old", ""] {
                fs::write(&to, old).unwrap();
                let error = rename(&from, &to).unwrap_err();
                assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
                assert_eq!(fs::read(&to).unwrap(), old.as_bytes());
                assert_eq!(fs::read(&from).unwrap(), b"new");
            }
        }
    }

    #[test]
    fn a_file_takes_the_place_of_another_one() {
        let folder = TestFolder::new();
        let (from, to) = (folder.path().join("from"), folder.path().join("to"));
        for old in [None, Some("old")] {
            fs::write(&from, "new").unwrap();
            if let Some(old) = old {
                fs::write(&to, old).unwrap();
            }
            replace_file(&from, &to).unwrap();
            assert_eq!(fs::read(&to).unwrap(), b"new");
            assert_eq!(folder.names(), ["to"]);
        }
        let error = replace_file(&from, &to).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert_eq!(fs::read(&to).unwrap(), b"new");
        fs::write(&from, "new").unwrap();
        fs::create_dir(folder.path().join("folder")).unwrap();
        let error = replace_file(&from, &folder.path().join("folder")).unwrap_err();
        assert!(!crate::files::is_in_use(&error));
        assert_eq!(folder.names(), ["folder", "from", "to"]);
    }

    /// Whichever of both files it is, and whatever is allowed to others.
    #[cfg(windows)]
    #[test]
    fn a_file_that_is_open_elsewhere_is_in_use() {
        use std::os::windows::fs::OpenOptionsExt;
        for (open, share) in [("to", 3), ("to", 1), ("to", 0), ("from", 3), ("from", 0)] {
            let folder = TestFolder::new();
            let (from, to) = (folder.path().join("from"), folder.path().join("to"));
            fs::write(&from, "new").unwrap();
            fs::write(&to, "old").unwrap();
            let mut options = File::options();
            let other = options.read(true).share_mode(share);
            let other = other.open(folder.path().join(open)).unwrap();
            let error = replace_file(&from, &to).unwrap_err();
            assert!(crate::files::is_in_use(&error), "{open} {share}");
            drop(other);
            assert_eq!(fs::read(&to).unwrap(), b"old");
            assert_eq!(fs::read(&from).unwrap(), b"new");
            replace_file(&from, &to).unwrap();
        }
    }

    /// That is no reason to try it again.
    #[cfg(windows)]
    #[test]
    fn a_protected_file_is_not_in_use() {
        let folder = TestFolder::new();
        let from = folder.path().join("from");
        fs::write(&from, "new").unwrap();
        let error = replace_file(&from, Path::new(r"C:\Windows")).unwrap_err();
        assert!(!crate::files::is_in_use(&error));
    }

    #[cfg(unix)]
    #[test]
    fn no_way_follows_a_link_that_leads_nowhere() {
        for rename in ways() {
            let folder = TestFolder::new();
            let (from, to) = (folder.path().join("from"), folder.path().join("to"));
            fs::write(&from, "new").unwrap();
            std::os::unix::fs::symlink("missing", &to).unwrap();
            let error = rename(&from, &to).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
            assert_eq!(folder.names(), ["from", "to"]);
        }
    }

    #[test]
    fn a_placeholder_does_not_stay_after_an_error() {
        let folder = TestFolder::new();
        let (from, to) = (folder.path().join("missing"), folder.path().join("to"));
        assert!(by_placeholder(&from, &to).is_err());
        assert_eq!(folder.names(), [""; 0]);
    }

    /// Another program has written into the placeholder or replaced it.
    #[test]
    fn a_placeholder_of_another_program_stays() {
        let folder = TestFolder::new();
        let (from, to) = (folder.path().join("from"), folder.path().join("to"));
        fs::write(&from, "new").unwrap();
        let placeholder = Placeholder::new(&to).unwrap();
        fs::write(&to, "other").unwrap();
        let error = placeholder.replace(&from, &to).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&to).unwrap(), b"other");
    }
}
