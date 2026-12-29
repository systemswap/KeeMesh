//! Files in a folder that other devices write to as well, for a sync target.
//!
//! The procedure of a sync decides what is written and in which order. It has to
//! know after every step whether something can have happened, also if the folder
//! belongs to a server and the connection broke in the middle.

use std::{
    ffi::OsString,
    fs::{self, File, Metadata},
    io,
    path::Path,
    time::SystemTime,
};

use keemesh_platform::files::{
    FileRights, FileStamp, forget_cached, is_in_use, open_to_overwrite, rename_new, replace_file,
    sync_folder, when_free,
};

use super::{
    Step, Watch,
    compare::{open_file, open_only_file},
    names::folder_of,
    temporary::{Access, Temporary, holds, write_pieces},
};

/// Why a change has not succeeded.
#[derive(Debug)]
pub(crate) enum NotDone {
    /// Everything is as before and stays so.
    Unchanged(io::Error),
    /// The change can have happened, in a part or as a whole, or can still
    /// happen.
    Unknown,
}

impl From<io::Error> for NotDone {
    fn from(error: io::Error) -> Self {
        Self::Unchanged(error)
    }
}

/// Whether the system refuses something with this error, in contrast to losing
/// the connection to the medium on the way. Whatever is missing here counts as
/// the latter.
fn is_refusal(error: &io::Error) -> bool {
    use io::ErrorKind as Kind;
    matches!(
        error.kind(),
        Kind::NotFound
            | Kind::NotADirectory
            | Kind::IsADirectory
            | Kind::DirectoryNotEmpty
            | Kind::PermissionDenied
            | Kind::ReadOnlyFilesystem
            | Kind::AlreadyExists
            | Kind::StorageFull
            | Kind::QuotaExceeded
            | Kind::FileTooLarge
            | Kind::InvalidFilename
            | Kind::InvalidInput
            | Kind::CrossesDevices
            | Kind::TooManyLinks
            | Kind::Unsupported
    ) || is_in_use(error)
}

/// Writes a new file with exactly this name.
///
/// It gets the rights of the file `like`. If there is none, whoever can use the
/// folder may do with it what is usual there: the others in the family are to
/// read it, and the content is encrypted.
///
/// # Errors
///
/// * [`io::ErrorKind::AlreadyExists`] if there is something with this name, also
///   if it appears at the same moment,
/// * [`io::ErrorKind::InvalidData`] if the medium has something else than was
///   written,
/// * the errors of the system,
/// * [`NotDone::Unknown`] if there may be an incomplete file now.
pub(crate) fn write_new(
    path: &Path,
    content: &[u8],
    like: &Path,
    watch: Watch<'_>,
) -> Result<(), NotDone> {
    let old = open_file(like).ok().flatten();
    let rights = old.and_then(|file| Some(FileRights::of(&file, &file.metadata().ok()?)));
    let access = rights.as_ref().map_or(Access::Usual, Access::Like);
    let write = || {
        let mut new = Temporary::write_at(path.to_owned(), content, access, watch)?;
        watch(Step::FlushFolder)?;
        sync_folder(folder_of(path))?;
        new.keep();
        Ok(())
    };
    write().map_err(|error: io::Error| {
        // The file of an interrupted write is removed. Only a look tells
        // whether that was possible.
        let is_gone = || match fs::symlink_metadata(path) {
            Ok(_) => false,
            Err(error) => error.kind() == io::ErrorKind::NotFound,
        };
        if error.kind() == io::ErrorKind::AlreadyExists || is_gone() {
            NotDone::Unchanged(error)
        } else {
            NotDone::Unknown
        }
    })
}

/// Writes a new content into a file that exists. If this is interrupted, the
/// file is damaged, so this is only for a folder in which files cannot be
/// renamed (SYNC-26b).
///
/// From the first byte on `watch` has no say any more. The quickest way to a
/// complete file is to go on.
///
/// # Errors
///
/// The errors of the system before the first byte, [`NotDone::Unknown`] after
/// it.
pub(crate) fn overwrite(path: &Path, content: &[u8], watch: Watch<'_>) -> Result<(), NotDone> {
    drop(open_only_file(path)?);
    let mut file = when_free(|| open_to_overwrite(path))?;
    let size = u64::try_from(content.len());
    let size = size.map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    watch(Step::Write)?;
    let mut write = || {
        write_pieces(&mut file, content, &mut || {
            let _ = watch(Step::Write);
            Ok(())
        })?;
        file.set_len(size)?;
        file.sync_all()?;
        forget_cached(&file);
        holds(&File::open(path)?, content, &|step| {
            let _ = watch(step);
            Ok(())
        })
    };
    match write() {
        Ok(true) => Ok(()),
        _ => Err(NotDone::Unknown),
    }
}

/// Gives a file another name in the same folder, in one step. If there is a file
/// with this name, it is replaced or, without `replaces`, stays.
///
/// # Errors
///
/// * [`io::ErrorKind::NotFound`] if there is no such file,
/// * [`io::ErrorKind::AlreadyExists`] if there is one with the new name and it
///   is to stay, or if another program has replaced it at the last moment,
/// * the errors of the system,
/// * [`NotDone::Unknown`].
pub(crate) fn rename(
    from: &Path,
    to: &Path,
    replaces: bool,
    watch: Watch<'_>,
) -> Result<(), NotDone> {
    let stamp = FileStamp::of_name(from)?;
    watch(Step::Rename)?;
    let renamed = if replaces {
        replace_seen(to, || replace_file(from, to))
    } else {
        when_free(|| rename_new(from, to))
    };
    if let Err(error) = renamed {
        // A server can have carried out a request whose answer got lost. The
        // system asks again then and hears that the file is not there.
        let is_as_before = is_at(&stamp, from) && !is_at(&stamp, to);
        return Err(if is_refusal(&error) && is_as_before {
            NotDone::Unchanged(error)
        } else {
            NotDone::Unknown
        });
    }
    // It has its new name, but may lose it with the power.
    let flush = || {
        watch(Step::FlushFolder)?;
        sync_folder(folder_of(to))
    };
    flush().map_err(|_: io::Error| NotDone::Unknown)
}

/// Lets `replace` replace a file, also if another program has it open for a moment.
/// What that one has changed in the meantime is not replaced: the caller has not
/// seen it.
fn replace_seen(file: &Path, mut replace: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    let mut seen = None;
    when_free(|| {
        let found = FileStamp::of_name(file).ok();
        if *seen.get_or_insert_with(|| found.clone()) != found {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        replace()
    })
}

/// Whether a name certainly stands for this file.
fn is_at(stamp: &FileStamp, path: &Path) -> bool {
    // Without numbers of files, size and time have to do.
    FileStamp::of_name(path)
        .is_ok_and(|found| stamp.is_same_file(&found).unwrap_or(*stamp == found))
}

/// Deletes a file.
///
/// # Errors
///
/// [`io::ErrorKind::NotFound`] if there is none, the errors of the system, and
/// [`NotDone::Unknown`].
pub(crate) fn remove(path: &Path, watch: Watch<'_>) -> Result<(), NotDone> {
    watch(Step::Delete)?;
    match when_free(|| fs::remove_file(path)) {
        Ok(()) => {
            // After a power failure it could be there again. It is a file that
            // nobody uses, so that does no harm.
            let _ = sync_folder(folder_of(path));
            Ok(())
        }
        Err(error) if is_refusal(&error) => Err(NotDone::Unchanged(error)),
        Err(_) => Err(NotDone::Unknown),
    }
}

/// The time by the clock of whoever sets the times in a folder: the one that a
/// new file gets. The file has this name, is empty and is removed again.
///
/// # Errors
///
/// The errors of the system.
pub(crate) fn time_of_new_file(path: &Path) -> io::Result<SystemTime> {
    let file = File::create_new(path)?;
    let times = FileStamp::of(&file).and_then(|stamp| Ok((stamp, file.metadata()?)));
    drop(file);
    // If this fails, the file is removed with those of interrupted syncs.
    let _ = fs::remove_file(path);
    let (stamp, metadata) = times?;
    // The device can set the time of the content itself, but never the other one.
    stamp.changed().map_or_else(|| metadata.modified(), Ok)
}

/// The files and folders in a folder. `next` is asked before every one.
///
/// What disappears in the meantime is left out.
///
/// # Errors
///
/// The errors of the system and of `next`.
pub(crate) fn list(
    folder: &Path,
    next: &dyn Fn() -> io::Result<()>,
) -> io::Result<Vec<(OsString, Metadata)>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder)? {
        next()?;
        let entry = entry?;
        // Of the link and not of what it leads to: only the link would be
        // deleted.
        if let Ok(metadata) = entry.metadata() {
            found.push((entry.file_name(), metadata));
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use keemesh_platform::testing::TestFolder;

    use super::*;

    /// Another program has the file open at the first try.
    #[test]
    fn only_the_file_that_was_seen_is_replaced() {
        for (is_changed, expected) in [(false, None), (true, Some(io::ErrorKind::AlreadyExists))] {
            let folder = TestFolder::new();
            let file = folder.path().join("file");
            fs::write(&file, "one").unwrap();
            let tries = Cell::new(0);
            let result = replace_seen(&file, || {
                tries.set(tries.get() + 1);
                if tries.get() > 1 {
                    return Ok(());
                }
                if is_changed {
                    fs::write(&file, "another one").unwrap();
                }
                Err(io::ErrorKind::ResourceBusy.into())
            });
            assert_eq!(result.err().map(|error| error.kind()), expected);
            assert_eq!(tries.get(), if is_changed { 1 } else { 2 });
        }
    }
}
