//! Opening a file with regard to the other programs that use it.
//!
//! Under Windows every program says when it opens a file what others may do with it
//! in the meantime. Everything else is refused, to them and to those who come later.

use std::{fs::File, io, os::windows::fs::OpenOptionsExt, path::Path};

use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_WRITE_DATA,
};

use crate::files::is_in_use;

/// Opens a file or a folder only to ask for its properties. This works whatever
/// other programs do with it, and they do not notice. A link is followed unless its
/// own properties are asked for.
pub(crate) fn open_for_a_look(path: &Path, is_link_itself: bool) -> io::Result<File> {
    // Without this one no folder can be opened.
    let mut flags = FILE_FLAG_BACKUP_SEMANTICS;
    if is_link_itself {
        flags |= FILE_FLAG_OPEN_REPARSE_POINT;
    }
    let mut options = File::options();
    options.access_mode(FILE_READ_ATTRIBUTES.0);
    options.custom_flags(flags.0).open(path)
}

/// Checks whether the user may write into a file or add one to a folder, by all that
/// Windows knows: the mark at the file, the rights, and those of a share.
pub(crate) fn check_writable(path: &Path) -> io::Result<()> {
    let mut options = File::options();
    // For a folder this is the right to add a file to it.
    options.access_mode(FILE_WRITE_DATA.0);
    let result = options
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(path);
    match result {
        // The rights are looked at first.
        Err(error) if is_in_use(&error) => Ok(()),
        result => result.map(drop),
    }
}

/// Opens a file for reading if nobody has it open for writing. Until it is closed,
/// nobody can.
pub(crate) fn open_unwritten(path: &Path) -> io::Result<File> {
    let others = FILE_SHARE_READ | FILE_SHARE_DELETE;
    File::options().read(true).share_mode(others.0).open(path)
}

/// Opens a file whose content is overwritten. Until it is closed, nobody else can
/// write into it.
///
/// Somebody who only reads can have locked a part of it. That would refuse the
/// writing in the middle of the file, so it is an error before the first byte.
pub(crate) fn open_to_overwrite(path: &Path) -> io::Result<File> {
    let mut options = File::options();
    options.read(true).write(true);
    let probe = options.open(path)?;
    probe.try_lock().map_err(io::Error::from)?;
    // At the latest the closing gives the lock back. It would count for the caller
    // as well, who reads the file with a second handle.
    let _ = probe.unlock();
    drop(probe);
    options.share_mode(FILE_SHARE_READ.0).open(path)
}
