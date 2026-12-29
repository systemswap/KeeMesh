//! A new file on its way to its real name.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

use keemesh_platform::files::{
    FileRights, FileStamp, forget_cached, rename_new, replace_file, when_free,
};

use super::{
    Step, Watch,
    names::{folder_of, temporary_name},
};

/// Bytes that are written or compared at once.
const PIECE: usize = 1 << 20;

/// After this number of pieces the medium has to take what was written so far.
/// Otherwise the last step of a large file would take as long as the whole one
/// on a slow medium, and would look as if nothing happened any more.
const PIECES_AT_ONCE: usize = 8;

/// Who may read and write a new file.
#[derive(Debug, Clone, Copy)]
pub(super) enum Access<'a> {
    /// Only the user.
    Private,
    /// The same people as another file.
    Like(&'a FileRights),
    /// Whoever may do that with new files in this folder.
    Usual,
}

/// A complete file with a name of its own. It is removed on release unless it
/// has got its real name.
pub(super) struct Temporary {
    path: PathBuf,
    /// `None` until the file has told it.
    stamp: Option<FileStamp>,
    is_placed: bool,
}

impl Temporary {
    /// Writes a file beside `target` and proves that the medium has it.
    ///
    /// # Errors
    ///
    /// Those of [`Temporary::write_at`].
    pub(super) fn write(
        target: &Path,
        content: &[u8],
        access: Access<'_>,
        watch: Watch<'_>,
    ) -> io::Result<Self> {
        let path = folder_of(target).join(temporary_name(target)?);
        Self::write_at(path, content, access, watch)
    }

    /// Writes a file with this name and proves that the medium has it.
    ///
    /// # Errors
    ///
    /// [`io::ErrorKind::AlreadyExists`] if the name is taken,
    /// [`io::ErrorKind::InvalidData`] if the medium has something else than
    /// was written, and the errors of the system. The file is removed.
    pub(super) fn write_at(
        path: PathBuf,
        content: &[u8],
        access: Access<'_>,
        watch: Watch<'_>,
    ) -> io::Result<Self> {
        watch(Step::Create)?;
        let mut file = create(&path, matches!(access, Access::Usual))?;
        let mut new = Self {
            path,
            stamp: None,
            is_placed: false,
        };
        new.stamp = Some(FileStamp::of(&file)?);
        write_pieces(&mut file, content, &mut || watch(Step::Write))?;
        watch(Step::Rights)?;
        if let Access::Like(rights) = access {
            rights.apply(&file);
        }
        watch(Step::Flush)?;
        file.sync_all()?;
        forget_cached(&file);
        drop(file);
        if holds(&File::open(&new.path)?, content, watch)? {
            Ok(new)
        } else {
            Err(io::ErrorKind::InvalidData.into())
        }
    }

    /// The name is the real one already.
    pub(super) fn keep(&mut self) {
        self.is_placed = true;
    }

    /// Takes the place of a file. After an error both are as before. If another
    /// program has one of them open, the caller decides whether to try it again.
    pub(super) fn replace(&mut self, target: &Path) -> io::Result<()> {
        replace_file(&self.path, target)?;
        self.is_placed = true;
        Ok(())
    }

    /// Takes a name that is free. If it is not, the error is
    /// [`io::ErrorKind::AlreadyExists`], and another name can be tried.
    pub(super) fn place_new(&mut self, target: &Path) -> io::Result<()> {
        when_free(|| rename_new(&self.path, target))?;
        self.is_placed = true;
        Ok(())
    }

    /// Whether a name stands for this file.
    pub(super) fn is_at(&self, path: &Path) -> bool {
        let (Ok(found), Some(own)) = (FileStamp::of_name(path), &self.stamp) else {
            return false;
        };
        own.is_same_file(&found) != Some(false)
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        // Without a stamp the file is a moment old and empty.
        if !self.is_placed && (self.stamp.is_none() || self.is_at(&self.path)) {
            let _ = when_free(|| fs::remove_file(&self.path));
        }
    }
}

/// Creates a file, which nobody else can open unless it is `usual`.
fn create(path: &Path, usual: bool) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if !usual {
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    #[cfg(not(unix))]
    let _ = usual;
    options.open(path)
}

/// Writes a content from the current position on. `next` is asked before every
/// piece.
pub(super) fn write_pieces(
    file: &mut File,
    content: &[u8],
    next: &mut dyn FnMut() -> io::Result<()>,
) -> io::Result<()> {
    for (number, piece) in content.chunks(PIECE).enumerate() {
        next()?;
        if number > 0 && number.is_multiple_of(PIECES_AT_ONCE) {
            file.sync_data()?;
        }
        file.write_all(piece)?;
    }
    Ok(())
}

/// Whether a file has exactly this content from the current position on.
pub(super) fn holds(mut file: &File, content: &[u8], watch: Watch<'_>) -> io::Result<bool> {
    let mut piece = vec![0; PIECE.min(content.len())];
    watch(Step::ReadBack)?;
    for (number, expected) in content.chunks(PIECE).enumerate() {
        if number > 0 {
            watch(Step::ReadBack)?;
        }
        let piece = piece.get_mut(..expected.len()).unwrap_or_default();
        match file.read_exact(piece) {
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(false),
            result => result?,
        }
        if piece != expected {
            return Ok(false);
        }
    }
    Ok(file.read(&mut [0])? == 0)
}
