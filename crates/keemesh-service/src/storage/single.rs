//! Writing a file once: a new one, or one that belongs to this program alone.

use std::{
    ffi::OsString,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

use keemesh_platform::files::{FileRights, rename_new, sync_folder, when_free};

use super::{
    Step, Watch,
    compare::open_file,
    names::{beside_name, damaged_name, folder_of, follow_links, free_name, temporary_name},
    temporary::{Access, Temporary},
};

/// Writes a new file that only the user can read.
///
/// # Errors
///
/// [`io::ErrorKind::AlreadyExists`] if there is something with this name, also
/// if it appears at the same moment, and the errors of the system. There is
/// no new file then.
pub(crate) fn create_new(path: &Path, content: &[u8], watch: Watch<'_>) -> io::Result<()> {
    create(path, temporary_name, content, watch, |new| {
        new.place_new(path).map(|()| path.to_owned())
    })
    .map(|_| ())
}

/// Like [`create_new`], but with a free name that resembles the one of `file`.
/// Returns the name.
pub(crate) fn create_beside(file: &Path, content: &[u8], watch: Watch<'_>) -> io::Result<PathBuf> {
    create(file, temporary_name, content, watch, |new| {
        free_name(file, beside_name, |path| new.place_new(path))
    })
}

/// Gives the name that a new file for this one has until it is complete.
pub(super) type Name = fn(&Path) -> io::Result<OsString>;

/// Writes a new file near another one. `place` gives it its real name and returns it.
pub(super) fn create(
    near: &Path,
    name: Name,
    content: &[u8],
    watch: Watch<'_>,
    place: impl FnOnce(&mut Temporary) -> io::Result<PathBuf>,
) -> io::Result<PathBuf> {
    let path = folder_of(near).join(name(near)?);
    let mut new = Temporary::write_at(path, content, Access::Private, watch)?;
    watch(Step::Rename)?;
    let path = place(&mut new)?;
    let force = || make_permanent(&path, watch);
    finish(&path, |path| new.is_at(path), force)?;
    Ok(path)
}

/// Forces a new file that has its name to the medium. `is_it` tells whether a name
/// stands for this file.
pub(super) fn finish(
    path: &Path,
    is_it: impl Fn(&Path) -> bool,
    force: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let result = force();
    if result.is_err() && is_it(path) {
        // The caller learns that there is no file, so there must be none: a
        // second try would find its name taken.
        let _ = fs::remove_file(path);
    }
    result
}

/// Replaces a file whatever it contains, or creates it. For the files of the
/// program itself, never for a database.
pub(crate) fn replace_any(path: &Path, content: &[u8], watch: Watch<'_>) -> io::Result<()> {
    let target = follow_links(path)?;
    let old = open_file(&target).ok().flatten();
    replace(&target, temporary_name, old, content, watch)
}

/// `old` is the file that is replaced. It is closed before: not every file
/// system lets Windows replace a file that is open.
pub(super) fn replace(
    target: &Path,
    name: Name,
    old: Option<File>,
    content: &[u8],
    watch: Watch<'_>,
) -> io::Result<()> {
    let rights = old.and_then(|file| Some(FileRights::of(&file, &file.metadata().ok()?)));
    let access = rights.as_ref().map_or(Access::Private, Access::Like);
    let path = folder_of(target).join(name(target)?);
    let mut new = Temporary::write_at(path, content, access, watch)?;
    watch(Step::Rename)?;
    when_free(|| new.replace(target))?;
    make_permanent(target, watch)
}

/// Makes sure that a file has its name after a power failure as well. For a file
/// that is already as it should be: it can come from a write whose last step has
/// failed.
///
/// # Errors
///
/// The errors of the system.
pub(crate) fn make_permanent(path: &Path, watch: Watch<'_>) -> io::Result<()> {
    let target = follow_links(path)?;
    watch(Step::FlushFolder)?;
    sync_folder(folder_of(&target))
}

/// Gives a damaged file another name, so that it is kept when a new one is
/// written. Returns the name.
pub(crate) fn move_aside(path: &Path) -> io::Result<PathBuf> {
    let target = follow_links(path)?;
    let name = free_name(&target, damaged_name, |name| rename_new(&target, name))?;
    sync_folder(folder_of(&name))?;
    Ok(name)
}

/// Checks that a new file would have a folder.
pub(crate) fn check_folder_of(file: &Path) -> io::Result<()> {
    if fs::metadata(folder_of(file))?.is_dir() {
        Ok(())
    } else {
        Err(io::ErrorKind::NotADirectory.into())
    }
}
