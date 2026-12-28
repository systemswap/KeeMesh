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

use keemesh_platform::files::{FileRights, FileStamp, forget_cached, rename_new, sync_folder};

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
    )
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
    let mut file = File::options().read(true).write(true).open(path)?;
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
///   is to stay,
/// * the errors of the system,
/// * [`NotDone::Unknown`].
pub(crate) fn rename(
    from: &Path,
    to: &Path,
    replaces: bool,
    watch: Watch<'_>,
) -> Result<(), NotDone> {
    let stamp = FileStamp::of(&fs::symlink_metadata(from)?);
    watch(Step::Rename)?;
    let renamed = if replaces {
        fs::rename(from, to)
    } else {
        rename_new(from, to)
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

/// Whether a name certainly stands for this file.
fn is_at(stamp: &FileStamp, path: &Path) -> bool {
    let found = fs::symlink_metadata(path).map(|metadata| FileStamp::of(&metadata));
    // Without numbers of files, size and time have to do.
    found.is_ok_and(|found| stamp.is_same_file(&found).unwrap_or(*stamp == found))
}

/// Deletes a file.
///
/// # Errors
///
/// [`io::ErrorKind::NotFound`] if there is none, the errors of the system, and
/// [`NotDone::Unknown`].
pub(crate) fn remove(path: &Path, watch: Watch<'_>) -> Result<(), NotDone> {
    watch(Step::Delete)?;
    match fs::remove_file(path) {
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
    let metadata = file.metadata();
    drop(file);
    // If this fails, the file is removed with those of interrupted syncs.
    let _ = fs::remove_file(path);
    let metadata = metadata?;
    #[cfg(unix)]
    {
        use std::{
            os::unix::fs::MetadataExt,
            time::{Duration, UNIX_EPOCH},
        };
        // The device can set the time of the content itself, but never this one.
        let time = u64::try_from(metadata.ctime()).ok().zip(
            u32::try_from(metadata.ctime_nsec())
                .ok()
                .filter(|rest| *rest < 1_000_000_000),
        );
        time.and_then(|(seconds, rest)| UNIX_EPOCH.checked_add(Duration::new(seconds, rest)))
            .ok_or_else(|| io::ErrorKind::InvalidData.into())
    }
    #[cfg(not(unix))]
    metadata.modified()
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
