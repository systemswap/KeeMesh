//! Who may read and write a file.

#[cfg(not(windows))]
use std::fs;
use std::{
    fs::{File, Metadata},
    io,
    path::Path,
};

/// The rights of a file, to be given to the one that takes its place.
///
/// Best effort: a user cannot give a file to somebody else, and some file
/// systems know no rights. The result never allows more people than the
/// original did.
#[derive(Debug, Clone)]
pub struct FileRights {
    #[cfg(unix)]
    mode: u32,
    #[cfg(unix)]
    owner: u32,
    #[cfg(unix)]
    group: u32,
    /// Attributes of the file system: the list of further people with rights
    /// and what other programs have noted.
    #[cfg(target_os = "linux")]
    attributes: Vec<(std::ffi::CString, Vec<u8>)>,
    /// What the file has not got from its folder. `None` if there is nothing.
    #[cfg(windows)]
    list: Option<crate::windows::AccessList>,
}

impl FileRights {
    /// The rights of an open file.
    #[must_use]
    pub fn of(file: &File, metadata: &Metadata) -> Self {
        #[cfg(not(any(target_os = "linux", windows)))]
        let _ = file;
        #[cfg(not(unix))]
        let _ = metadata;
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Self {
            #[cfg(unix)]
            mode: metadata.mode() & 0o777,
            #[cfg(unix)]
            owner: metadata.uid(),
            #[cfg(unix)]
            group: metadata.gid(),
            #[cfg(target_os = "linux")]
            attributes: attributes::read(file),
            #[cfg(windows)]
            list: crate::windows::AccessList::of(file),
        }
    }

    /// Gives a file these rights. The file belongs to the user who runs the
    /// program. Until then it is closed to everybody else or, under Windows, has the
    /// rights that its folder passes on.
    pub fn apply(&self, file: &File) {
        #[cfg(unix)]
        self.apply_unix(file);
        #[cfg(windows)]
        if let Some(list) = &self.list {
            let _ = list.apply(file);
        }
        #[cfg(not(any(unix, windows)))]
        let _ = file;
    }

    #[cfg(unix)]
    fn apply_unix(&self, file: &File) {
        use std::os::unix::fs::{PermissionsExt, fchown};
        // Only the administrator can keep another owner. Everybody can keep a
        // group to which they belong.
        let has_group = fchown(file, Some(self.owner), Some(self.group)).is_ok()
            || fchown(file, None, Some(self.group)).is_ok();
        #[cfg(target_os = "linux")]
        attributes::write(file, &self.attributes, has_group);
        let mode = if has_group {
            self.mode
        } else {
            // The file has another group now. What the old one was allowed is
            // no business of the new one.
            let others = self.mode & 0o007;
            self.mode & 0o707 | others << 3
        };
        let _ = file.set_permissions(fs::Permissions::from_mode(mode));
    }
}

/// Checks whether the user may change a file, without touching it. Of a folder it
/// tells whether a file can be added to it, but on some platforms not every reason
/// against it is known.
///
/// A file can be replaced although it is write-protected, because only the
/// rights of the folder count for that. Whoever has protected it does not
/// expect this.
///
/// # Errors
///
/// [`io::ErrorKind::PermissionDenied`] or
/// [`io::ErrorKind::ReadOnlyFilesystem`], and the errors of the system if the
/// file cannot be found.
pub fn check_writable(path: &Path) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    return Ok(rustix::fs::access(path, rustix::fs::Access::WRITE_OK)?);
    #[cfg(windows)]
    return crate::windows::check_writable(path);
    #[cfg(not(any(target_os = "linux", windows)))]
    if fs::metadata(path)?.permissions().readonly() {
        Err(io::ErrorKind::PermissionDenied.into())
    } else {
        Ok(())
    }
}

/// Whether a file belongs to the user who runs the program. Only Linux is asked. On the
/// other systems, whoever may delete a file is the one who decides about it.
#[must_use]
pub fn is_of_user(metadata: &Metadata) -> bool {
    #[cfg(target_os = "linux")]
    return std::os::unix::fs::MetadataExt::uid(metadata) == rustix::process::geteuid().as_raw();
    #[cfg(not(target_os = "linux"))]
    {
        let _ = metadata;
        true
    }
}

/// The attributes that belong to the rights or were set by programs of the
/// user. All others belong to the system.
#[cfg(target_os = "linux")]
mod attributes {
    use std::{
        ffi::{CStr, CString},
        fs::File,
    };

    use rustix::fs::{XattrFlags, fgetxattr, flistxattr, fsetxattr};

    /// The access control list: people and groups with rights of their own.
    const ACCESS_LIST: &[u8] = b"system.posix_acl_access";
    /// The attributes of programs start with this.
    const OF_PROGRAMS: &[u8] = b"user.";
    /// Largest value and largest list of names that the system allows.
    const MAX_SIZE: usize = 1 << 16;

    pub(super) fn read(file: &File) -> Vec<(CString, Vec<u8>)> {
        let mut names = vec![0; MAX_SIZE];
        let Ok(size) = flistxattr(file, names.as_mut_slice()) else {
            return Vec::new();
        };
        let names = names.get(..size).unwrap_or_default();
        let mut found = Vec::new();
        for name in names.split_inclusive(|byte| *byte == 0) {
            let Ok(name) = CStr::from_bytes_with_nul(name) else {
                continue;
            };
            let bytes = name.to_bytes();
            if bytes != ACCESS_LIST && !bytes.starts_with(OF_PROGRAMS) {
                continue;
            }
            let mut value = vec![0; MAX_SIZE];
            if let Ok(size) = fgetxattr(file, name, value.as_mut_slice()) {
                value.truncate(size);
                found.push((name.to_owned(), value));
            }
        }
        found
    }

    /// Without the group of the original, the access control list stays away
    /// too: it names the rights of the group of the file as well.
    pub(super) fn write(file: &File, attributes: &[(CString, Vec<u8>)], has_group: bool) {
        for (name, value) in attributes {
            if has_group || name.to_bytes() != ACCESS_LIST {
                let _ = fsetxattr(file, name.as_c_str(), value, XattrFlags::empty());
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::testing::TestFolder;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    fn rights(path: &Path) -> FileRights {
        let file = File::open(path).unwrap();
        FileRights::of(&file, &file.metadata().unwrap())
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().mode() & 0o7777
    }

    #[test]
    fn a_file_gets_the_rights_of_another_one() {
        let folder = TestFolder::new();
        let (old, new) = (folder.path().join("old"), folder.path().join("new"));
        fs::write(&old, "").unwrap();
        for expected in [0o600, 0o640, 0o664, 0o444] {
            fs::set_permissions(&old, fs::Permissions::from_mode(expected)).unwrap();
            let file = File::create(&new).unwrap();
            rights(&old).apply(&file);
            assert_eq!(mode(&new), expected);
            fs::remove_file(&new).unwrap();
        }
    }

    /// Nobody can give a file to a group to which they do not belong. The
    /// test does not hold for the administrator, who can.
    #[test]
    fn a_foreign_group_gives_no_rights_to_the_own_one() {
        let folder = TestFolder::new();
        let path = folder.path().join("file");
        let file = File::create(&path).unwrap();
        if file.metadata().unwrap().uid() == 0 {
            return;
        }
        let mut rights = rights(&path);
        rights.group = 0;
        for (mode_before, expected) in [(0o660, 0o600), (0o664, 0o644), (0o640, 0o600)] {
            rights.mode = mode_before;
            rights.apply(&file);
            assert_eq!(mode(&path), expected);
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn attributes_of_programs_are_kept() {
        use rustix::fs::{XattrFlags, getxattr, setxattr};
        let folder = TestFolder::new();
        let (old, new) = (folder.path().join("old"), folder.path().join("new"));
        fs::write(&old, "").unwrap();
        if setxattr(&old, "user.example", b"value", XattrFlags::empty()).is_err() {
            return;
        }
        let file = File::create(&new).unwrap();
        rights(&old).apply(&file);
        let mut value = [0; 20];
        let size = getxattr(&new, "user.example", &mut value[..]).unwrap();
        assert_eq!(&value[..size], b"value");
    }

    #[test]
    fn rights_are_recognised() {
        let folder = TestFolder::new();
        let path = folder.path().join("file");
        fs::write(&path, "").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o400)).unwrap();
        if fs::metadata(&path).unwrap().uid() != 0 {
            let error = check_writable(&path).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        }
    }
}

#[cfg(test)]
mod tests_everywhere {
    use super::*;
    use crate::testing::TestFolder;
    use std::fs;

    #[test]
    #[allow(clippy::permissions_set_readonly_false)]
    fn a_protected_file_is_recognised() {
        let folder = TestFolder::new();
        let path = folder.path().join("file");
        let missing = check_writable(&path).unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
        fs::write(&path, "").unwrap();
        check_writable(&path).unwrap();
        check_writable(folder.path()).unwrap();
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions.clone()).unwrap();
        // The administrator of a Unix may do it all the same.
        if File::options().write(true).open(&path).is_err() {
            let error = check_writable(&path).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        }
        permissions.set_readonly(false);
        fs::set_permissions(&path, permissions).unwrap();
    }

    /// The question does not disturb anybody, and nobody can keep it from being
    /// answered.
    #[test]
    fn a_file_in_use_is_writable() {
        let folder = TestFolder::new();
        let path = folder.path().join("file");
        fs::write(&path, "").unwrap();
        let mut options = File::options();
        options.read(true);
        #[cfg(windows)]
        std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 0);
        let _open = options.open(&path).unwrap();
        check_writable(&path).unwrap();
    }
}
