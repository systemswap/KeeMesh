//! Renaming without replacing.

use std::{
    fs::{self, File},
    io,
    path::Path,
};

use super::{FileStamp, is_not_supported};

/// Gives a file another name in the same folder or file system, but never the
/// name of a file that exists, also if it appears at the same moment.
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
        match rename(from, to) {
            Err(error) if is_not_supported(&error) => {}
            result => return result,
        }
    }
    Err(io::ErrorKind::Unsupported.into())
}

/// The system does it. Not every file system can; network file systems often
/// cannot.
fn in_one_step(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        Ok(renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?)
    }
    #[cfg(not(target_os = "linux"))]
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
    /// replace a file that is open, and does not tell the number anyway.
    _open: Option<File>,
}

impl Placeholder {
    fn new(name: &Path) -> io::Result<Self> {
        let file = File::create_new(name)?;
        Ok(Self {
            stamp: FileStamp::of(&file.metadata()?),
            _open: cfg!(unix).then_some(file),
        })
    }

    fn replace(&self, from: &Path, to: &Path) -> io::Result<()> {
        if !self.is_still(to) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        fs::rename(from, to)
    }

    /// Whether the name still stands for this empty file.
    fn is_still(&self, name: &Path) -> bool {
        fs::symlink_metadata(name).is_ok_and(|found| {
            let is_same_file = self.stamp.is_same_file(&FileStamp::of(&found));
            found.len() == 0 && is_same_file != Some(false)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestFolder;

    type Way = fn(&Path, &Path) -> io::Result<()>;

    fn ways() -> Vec<Way> {
        let mut ways: Vec<Way> = vec![rename_new, by_second_name, by_placeholder];
        if cfg!(target_os = "linux") {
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
