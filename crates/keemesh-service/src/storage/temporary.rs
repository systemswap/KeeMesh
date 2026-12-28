//! A new file on its way to its real name.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

use keemesh_platform::files::{FileRights, FileStamp, forget_cached, rename_new};

use super::{
    Step, Watch,
    names::{folder_of, temporary_name},
};

/// Bytes that are written or compared at once.
const PIECE: usize = 1 << 20;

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
    /// Without rights that it is to have, only the user can read it.
    ///
    /// # Errors
    ///
    /// [`io::ErrorKind::InvalidData`] if the medium has something else than
    /// was written, and the errors of the system. The file is removed.
    pub(super) fn write(
        target: &Path,
        content: &[u8],
        rights: Option<&FileRights>,
        watch: Watch<'_>,
    ) -> io::Result<Self> {
        let path = folder_of(target).join(temporary_name(target)?);
        watch(Step::Create)?;
        let mut file = create_private(&path)?;
        let mut new = Self {
            path,
            stamp: None,
            is_placed: false,
        };
        new.stamp = Some(FileStamp::of(&file.metadata()?));
        for piece in content.chunks(PIECE) {
            watch(Step::Write)?;
            file.write_all(piece)?;
        }
        watch(Step::Rights)?;
        if let Some(rights) = rights {
            rights.apply(&file);
        }
        watch(Step::Flush)?;
        file.sync_all()?;
        forget_cached(&file);
        drop(file);
        watch(Step::ReadBack)?;
        if !holds(&new.path, content)? {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(new)
    }

    /// Takes the place of a file. After an error both are as before.
    pub(super) fn replace(&mut self, target: &Path) -> io::Result<()> {
        fs::rename(&self.path, target)?;
        self.is_placed = true;
        Ok(())
    }

    /// Takes a name that is free. If it is not, the error is
    /// [`io::ErrorKind::AlreadyExists`], and another name can be tried.
    pub(super) fn place_new(&mut self, target: &Path) -> io::Result<()> {
        rename_new(&self.path, target)?;
        self.is_placed = true;
        Ok(())
    }

    /// Whether a name stands for this file.
    pub(super) fn is_at(&self, path: &Path) -> bool {
        let found = fs::symlink_metadata(path).map(|metadata| FileStamp::of(&metadata));
        let (Ok(found), Some(own)) = (found, &self.stamp) else {
            return false;
        };
        own.is_same_file(&found) != Some(false)
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        // Without a stamp the file is a moment old and empty.
        if !self.is_placed && (self.stamp.is_none() || self.is_at(&self.path)) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Creates a file that nobody else can open.
fn create_private(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// Whether a file has exactly this content.
fn holds(path: &Path, content: &[u8]) -> io::Result<bool> {
    let mut file = File::open(path)?;
    let mut piece = vec![0; PIECE.min(content.len())];
    for expected in content.chunks(PIECE) {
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
