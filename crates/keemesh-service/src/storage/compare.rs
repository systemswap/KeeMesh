//! Whether a file is still the one that is known.

use std::{
    fs::{self, File},
    io::{self, Read},
    path::Path,
};

use keemesh_platform::files::FileStamp;
use sha2::{Digest as _, Sha256};

/// Bytes that are read at once.
const PIECE: usize = 1 << 16;

/// Recognises the content of a file. Two different contents never have the
/// same one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Digest([u8; 32]);

impl Digest {
    pub(super) fn of(content: &[u8]) -> Self {
        Self(Sha256::digest(content).into())
    }

    pub(super) fn of_file(mut file: &File) -> io::Result<Self> {
        let mut hash = Sha256::new();
        let mut piece = vec![0; PIECE];
        loop {
            match file.read(&mut piece) {
                Ok(0) => return Ok(Self(hash.finalize().into())),
                Ok(size) => hash.update(piece.get(..size).unwrap_or_default()),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
    }
}

/// How a file differs from the state that is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileState {
    /// It has the content that was read or written last.
    Unchanged,
    /// Another program has changed or replaced it, or it cannot be read any
    /// more.
    Changed,
    /// There is no file with this name, but its folder is there.
    Missing,
}

/// What [`compare`] has found.
#[derive(Debug)]
pub(super) enum Found {
    Same(Present),
    Changed,
    Missing,
}

/// The file whose content was compared.
#[derive(Debug)]
pub(super) struct Present(FileStamp);

impl Present {
    /// Whether the name still stands for this file, and nobody has touched it
    /// since. This is much faster than another comparison.
    pub(super) fn is_still(&self, path: &Path) -> bool {
        // A network file system asks the server when a file is opened, but may
        // answer from memory when only its properties are asked for.
        File::open(path).is_ok_and(|file| self.is(&file))
    }

    /// Whether this open file is the one, and nobody has touched it since.
    pub(super) fn is(&self, file: &File) -> bool {
        let metadata = file.metadata();
        metadata.is_ok_and(|metadata| FileStamp::of(&metadata) == self.0)
    }

    /// Whether the name stands for this file, whatever has happened to it. If
    /// the platform does not tell, any file with this name counts.
    pub(super) fn has_name(&self, path: &Path) -> bool {
        let metadata = fs::metadata(path);
        let is_same = |metadata| self.0.is_same_file(&FileStamp::of(&metadata));
        metadata.is_ok_and(|metadata| is_same(metadata) != Some(false))
    }
}

/// Compares the content of a file with the one that is known. Size and time
/// alone would not be enough: some programs set the old time after a change.
///
/// A file that cannot be read counts as changed. Whatever it is, it is not
/// known.
pub(super) fn compare(path: &Path, known: &Digest) -> Found {
    let look = || {
        let Some(file) = open_file(path)? else {
            return Ok(Found::Changed);
        };
        // Taken before the content, so that a change while it is read shows
        // up in the next look.
        let stamp = FileStamp::of(&file.metadata()?);
        let is_same = Digest::of_file(&file)? == *known;
        Ok(if is_same {
            Found::Same(Present(stamp))
        } else {
            Found::Changed
        })
    };
    look().unwrap_or_else(|error: io::Error| match error.kind() {
        io::ErrorKind::NotFound => Found::Missing,
        _ => Found::Changed,
    })
}

/// Opens a file for reading, or returns `None` if there is something else
/// with this name. Opening a pipe could take for ever.
pub(super) fn open_file(path: &Path) -> io::Result<Option<File>> {
    if fs::metadata(path)?.is_file() {
        File::open(path).map(Some)
    } else {
        Ok(None)
    }
}

/// Like [`open_file`] for a file that has to be there.
///
/// # Errors
///
/// The errors of the system, [`io::ErrorKind::IsADirectory`] or
/// [`io::ErrorKind::InvalidInput`] if there is something else.
pub(super) fn open_only_file(path: &Path) -> io::Result<File> {
    if let Some(file) = open_file(path)? {
        return Ok(file);
    }
    let is_folder = fs::metadata(path)?.is_dir();
    Err(if is_folder {
        io::ErrorKind::IsADirectory.into()
    } else {
        io::ErrorKind::InvalidInput.into()
    })
}
