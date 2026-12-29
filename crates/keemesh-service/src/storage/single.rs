//! Writing a file once: a new one, or one that belongs to this program alone.

use std::{
    fs::{self, DirBuilder, File},
    io::{self, Read},
    path::{Path, PathBuf},
};

use keemesh_core::file::{SIGNATURE_LENGTH, is_database};
use keemesh_platform::files::{FileRights, rename_new, sync_folder, when_free};

use super::{
    Step, Watch,
    compare::open_file,
    names::{beside_name, damaged_name, folder_of, follow_links, free_name},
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
    create(path, content, watch, |new| {
        new.place_new(path).map(|()| path.to_owned())
    })
    .map(|_| ())
}

/// Like [`create_new`], but with a free name that resembles the one of `file`.
/// Returns the name.
pub(crate) fn create_beside(file: &Path, content: &[u8], watch: Watch<'_>) -> io::Result<PathBuf> {
    create(file, content, watch, |new| {
        free_name(file, beside_name, |path| new.place_new(path))
    })
}

fn create(
    near: &Path,
    content: &[u8],
    watch: Watch<'_>,
    place: impl FnOnce(&mut Temporary) -> io::Result<PathBuf>,
) -> io::Result<PathBuf> {
    let mut new = Temporary::write(near, content, Access::Private, watch)?;
    watch(Step::Rename)?;
    let path = place(&mut new)?;
    let result = watch(Step::FlushFolder).and_then(|()| sync_folder(folder_of(&path)));
    if let Err(error) = result {
        // The caller learns that there is no file, so there must be none: a
        // second try would find its name taken.
        if new.is_at(&path) {
            let _ = fs::remove_file(&path);
        }
        return Err(error);
    }
    Ok(path)
}

/// Replaces a file whatever it contains, or creates it. For the files of the
/// program itself, never for a database.
pub(crate) fn replace_any(path: &Path, content: &[u8], watch: Watch<'_>) -> io::Result<()> {
    let target = follow_links(path)?;
    let old = open_file(&target).ok().flatten();
    replace(&target, old, content, watch)
}

/// Writes a file for the user, who has agreed that a file with this name is
/// replaced. A new one is private to the user, and one that is replaced keeps
/// its rights. If the name is a link, the file is written where it leads.
///
/// A database is never replaced, whether it is open or not and whatever the
/// name for it is: nobody wants that, but it is easily chosen by mistake.
///
/// # Errors
///
/// [`io::ErrorKind::AlreadyExists`] if the name stands for a database or for
/// something that is no file, and the errors of the system. A file that was
/// there before still has its content then, unless only the last step has
/// failed.
pub(crate) fn export(path: &Path, content: &[u8], watch: Watch<'_>) -> io::Result<()> {
    let target = follow_links(path)?;
    match open_file(&target) {
        Ok(Some(old)) if !begins_like_a_database(&old)? => {
            replace(&target, Some(old), content, watch)
        }
        Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
        // Nobody has agreed to replace a file that appears now.
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            create_new(&target, content, watch)
        }
        Err(error) => Err(error),
    }
}

fn begins_like_a_database(file: &File) -> io::Result<bool> {
    let mut start = Vec::with_capacity(SIGNATURE_LENGTH);
    let length = u64::try_from(SIGNATURE_LENGTH).unwrap_or(u64::MAX);
    file.take(length).read_to_end(&mut start)?;
    Ok(is_database(&start))
}

/// `old` is the file that is replaced. It is closed before: not every file
/// system lets Windows replace a file that is open.
fn replace(target: &Path, old: Option<File>, content: &[u8], watch: Watch<'_>) -> io::Result<()> {
    let rights = old.and_then(|file| Some(FileRights::of(&file, &file.metadata().ok()?)));
    let access = rights.as_ref().map_or(Access::Private, Access::Like);
    let mut new = Temporary::write(target, content, access, watch)?;
    watch(Step::Rename)?;
    when_free(|| new.replace(target))?;
    watch(Step::FlushFolder)?;
    sync_folder(folder_of(target))
}

/// Gives a damaged file another name, so that it is kept when a new one is
/// written. Returns the name.
pub(crate) fn move_aside(path: &Path) -> io::Result<PathBuf> {
    let target = follow_links(path)?;
    let name = free_name(&target, damaged_name, |name| {
        when_free(|| rename_new(&target, name))
    })?;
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

/// Creates a folder that only the user can open, and those above it. A folder
/// that exists stays as it is.
///
/// # Errors
///
/// [`io::ErrorKind::NotADirectory`] if there is a file with this name, and the
/// errors of the system.
pub(crate) fn create_folder(path: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path).map_err(|error| match error.kind() {
        // It would look as if the new file existed already.
        io::ErrorKind::AlreadyExists => io::ErrorKind::NotADirectory.into(),
        _ => error,
    })
}
