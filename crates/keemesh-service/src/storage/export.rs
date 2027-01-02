//! Writing an attachment for the user. It is not encrypted, so nothing of it may stay
//! in the folder when the program ends before the file is complete.
//!
//! Where the system knows files without a name, the new file is such a one until then,
//! and disappears by itself. Everywhere else, and for a file that is replaced, it has a
//! name of its own, by which a later export into the same folder finds and removes it.

use std::{
    fs::{self, File},
    io::{self, Read, Seek},
    path::Path,
    time::Duration,
};

use keemesh_core::file::{SIGNATURE_LENGTH, is_database};
use keemesh_platform::files::{FileStamp, NamelessFile, is_of_user};

use super::{
    Step, Watch,
    compare::open_file,
    names::{folder_of, follow_links, is_part, part_name},
    single::{create, finish, make_permanent, replace},
    temporary::{Temporary, holds, write_pieces},
};
use crate::error::of_file;

/// After this time nobody writes a part any more.
const DONE: Duration = Duration::from_secs(3600);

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
    remove_old_parts(folder_of(&target));
    match open_file(&target) {
        Ok(Some(old)) if !begins_like_a_database(&old)? => {
            let watch = |step| {
                watch(step)?;
                // A large attachment takes a while. The user has agreed to what was there
                // before.
                if step == Step::Rename && is_a_database(&target)? {
                    return Err(io::ErrorKind::AlreadyExists.into());
                }
                Ok(())
            };
            replace(&target, part_name, Some(old), content, &watch)
        }
        Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
        // Nobody has agreed to replace a file that appears now.
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let nameless = NamelessFile::create(folder_of(&target));
            create_plain(nameless, &target, content, watch)
        }
        // If even its name cannot be looked up, it is the folder.
        Err(error) if target.symlink_metadata().is_ok() => Err(of_file(error)),
        Err(error) => Err(error),
    }
}

/// Whether there is a database with this name. A file that is gone is none.
fn is_a_database(path: &Path) -> io::Result<bool> {
    match open_file(path) {
        Ok(Some(file)) => begins_like_a_database(&file),
        Ok(None) => Ok(false),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn begins_like_a_database(file: &File) -> io::Result<bool> {
    let mut start = Vec::with_capacity(SIGNATURE_LENGTH);
    let length = u64::try_from(SIGNATURE_LENGTH).unwrap_or(u64::MAX);
    file.take(length).read_to_end(&mut start)?;
    Ok(is_database(&start))
}

/// Writes a new file, without a name until it is complete if that is possible.
pub(super) fn create_plain(
    nameless: Option<NamelessFile>,
    target: &Path,
    content: &[u8],
    watch: Watch<'_>,
) -> io::Result<()> {
    if let Some(new) = nameless {
        let stamp = write_nameless(new.file(), content, watch)?;
        watch(Step::Rename)?;
        match new.place_new(target) {
            Ok(()) => {
                // Some file systems do not keep the content of a file without a name
                // for the case that the power fails: nobody could find it then.
                let force_all = || {
                    force(new.file(), watch)?;
                    make_permanent(target, watch)
                };
                return finish(target, |path| is_it(&stamp, path), force_all);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Err(error),
            // It gets no name here. Another file has one from the beginning.
            Err(_) => {}
        }
    }
    let place = |new: &mut Temporary| {
        new.place_new(target)?;
        Ok(target.to_owned())
    };
    create(target, part_name, content, watch, place).map(|_| ())
}

/// Writes a file and proves that the medium has it, as for one with a name.
fn write_nameless(mut file: &File, content: &[u8], watch: Watch<'_>) -> io::Result<FileStamp> {
    watch(Step::Create)?;
    let stamp = FileStamp::of(file)?;
    write_pieces(file, content, &mut || watch(Step::Write))?;
    // It has those of a private file from the beginning.
    watch(Step::Rights)?;
    force(file, watch)?;
    file.rewind()?;
    if holds(file, content, watch)? {
        Ok(stamp)
    } else {
        Err(io::ErrorKind::InvalidData.into())
    }
}

fn force(file: &File, watch: Watch<'_>) -> io::Result<()> {
    watch(Step::Flush)?;
    file.sync_all()
}

fn is_it(stamp: &FileStamp, path: &Path) -> bool {
    FileStamp::of_name(path).is_ok_and(|found| stamp.is_same_file(&found) != Some(false))
}

/// Removes the parts that exports have left in a folder when they were interrupted.
/// Nobody misses them: the attachment is in the database, and the user has seen that
/// there was no file.
fn remove_old_parts(folder: &Path) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        if !is_part(&entry.file_name()) {
            continue;
        }
        let Ok(found) = entry.metadata() else {
            continue;
        };
        let age = found.modified().ok().and_then(|time| time.elapsed().ok());
        let is_old = age.is_some_and(|age| age > DONE);
        if is_old && found.is_file() && is_of_user(&found) {
            let _ = fs::remove_file(entry.path());
        }
    }
}
