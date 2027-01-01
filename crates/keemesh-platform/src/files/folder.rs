//! Creating a folder so that it is still there after a power failure.

use std::{
    fs::{self, DirBuilder},
    io,
    path::Path,
};

use super::sync_folder;

/// Creates a folder that only the user can open, and those above it that are
/// missing. A folder that exists stays as it is.
///
/// Every new folder is made permanent in the one above it. A file is complete on
/// the medium when it has been written with care, but after a power failure
/// nobody finds it if the folder in which it lies is gone: most file systems
/// with a journal keep both together, and nothing promises it.
///
/// # Errors
///
/// [`io::ErrorKind::NotADirectory`] if there is a file with this name, and the
/// errors of the system. A folder that could not be made permanent is removed
/// again, so that a second try does not take it for a safe one.
pub fn create_private_folder(path: &Path) -> io::Result<()> {
    if path.is_dir() {
        return Ok(());
    }
    let above = match path.parent() {
        Some(above) if !above.as_os_str().is_empty() => above,
        _ => Path::new("."),
    };
    create_private_folder(above)?;
    let mut builder = DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    #[cfg(not(unix))]
    let _ = &mut builder;
    match builder.create(path) {
        Ok(()) => sync_folder(above).inspect_err(|_| {
            let _ = fs::remove_dir(path);
        }),
        // Another program was faster.
        Err(_) if path.is_dir() => Ok(()),
        // It would look as if something in the folder existed already.
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            Err(io::ErrorKind::NotADirectory.into())
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestFolder;

    #[test]
    fn a_folder_comes_with_those_above_it() {
        let folder = TestFolder::new();
        let path = folder.path().join("a").join("b");
        create_private_folder(&path).unwrap();
        assert!(path.is_dir());
        fs::write(path.join("file"), "content").unwrap();
        create_private_folder(&path).unwrap();
        assert!(path.join("file").is_file());
    }

    #[test]
    fn a_file_is_no_folder() {
        let folder = TestFolder::new();
        let path = folder.path().join("file");
        fs::write(&path, "content").unwrap();
        for path in [path.clone(), path.join("below")] {
            let error = create_private_folder(&path).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::NotADirectory);
        }
    }

    /// Something can be added to a folder that cannot be opened, but nobody can make
    /// it permanent there. That is how the test sees whether it was tried.
    #[test]
    #[cfg(unix)]
    fn a_folder_that_is_not_permanent_is_none() {
        use std::os::unix::fs::PermissionsExt;

        let folder = TestFolder::new();
        for (locked, new) in [("a", "a/b"), ("c", "c/d/e")] {
            let [locked, new] = [locked, new].map(|name| folder.path().join(name));
            create_private_folder(&locked).unwrap();
            let protect = |mode| {
                fs::set_permissions(&locked, fs::Permissions::from_mode(mode)).unwrap();
            };
            protect(0o300);
            let error = create_private_folder(&new).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
            protect(0o700);
            assert_eq!(fs::read_dir(&locked).unwrap().count(), 0);
            create_private_folder(&new).unwrap();
            assert!(new.is_dir());
        }
    }

    #[test]
    #[cfg(unix)]
    fn only_the_user_can_open_it() {
        use std::os::unix::fs::PermissionsExt;

        let folder = TestFolder::new();
        let path = folder.path().join("a").join("b");
        create_private_folder(&path).unwrap();
        for path in [path.as_path(), path.parent().unwrap()] {
            let mode = fs::metadata(path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
        }
    }
}
