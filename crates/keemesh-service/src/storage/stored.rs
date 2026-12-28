//! A file that other programs may change as well.

use std::{
    fs, io,
    io::Read,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use keemesh_platform::files::{FileRights, FileStamp, check_writable, device_of, sync_folder};

use super::{
    Step, Watch,
    compare::{Digest, FileState, Found, compare, open_file},
    names::{beside_name, folder_of, follow_links, free_name},
    temporary::Temporary,
};

/// How often a file is looked at again if it changes all the time.
const ROUNDS: u32 = 5;

/// How long a missing file may take to come back. Some programs, the original
/// among them, save by deleting the old file and renaming the new one.
const GRACE: Duration = Duration::from_millis(300);

/// A file with the state in which it was read or written last.
#[derive(Debug)]
pub(crate) struct StoredFile {
    /// The name that the user has given. It can be a link and stays one.
    path: PathBuf,
    digest: Digest,
    /// The rights that the file had when it was last seen.
    rights: Option<FileRights>,
    /// The device of its folder.
    device: Option<u64>,
}

/// What became of a new content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Written {
    /// The file has it.
    Replaced,
    /// The file was gone and exists again with the new content.
    Recreated,
    /// Another program has changed the file. The new content lies beside it,
    /// under this name, and this is the file from now on.
    Beside(PathBuf),
}

impl StoredFile {
    /// Reads a file. At most `limit` bytes and one more are read, so that the
    /// caller notices a file that is too large.
    ///
    /// # Errors
    ///
    /// The errors of the system, [`io::ErrorKind::IsADirectory`] or
    /// [`io::ErrorKind::InvalidInput`] if it is no file.
    pub(crate) fn read(path: &Path, limit: u64) -> io::Result<(Vec<u8>, Self)> {
        Self::read_while(path, limit, &|| {})
    }

    /// Reads a file. `other` stands for the other programs: it runs each time
    /// the end of the file was reached.
    pub(super) fn read_while(
        path: &Path,
        limit: u64,
        other: &dyn Fn(),
    ) -> io::Result<(Vec<u8>, Self)> {
        let target = follow_links(path)?;
        let mut round = 0;
        loop {
            round += 1;
            let Some(file) = open_file(&target)? else {
                let is_folder = fs::metadata(&target)?.is_dir();
                return Err(if is_folder {
                    io::ErrorKind::IsADirectory.into()
                } else {
                    io::ErrorKind::InvalidInput.into()
                });
            };
            let metadata = file.metadata()?;
            let expected = metadata.len().min(limit.saturating_add(1));
            let mut content = Vec::new();
            let size = usize::try_from(expected).map_err(|_| io::ErrorKind::OutOfMemory)?;
            content
                .try_reserve_exact(size)
                .map_err(|_| io::ErrorKind::OutOfMemory)?;
            (&file)
                .take(limit.saturating_add(1))
                .read_to_end(&mut content)?;
            other();
            // Another program was writing it. What was read may be a mixture.
            let is_settled = FileStamp::of(&metadata) == FileStamp::of(&file.metadata()?);
            if !is_settled && round < ROUNDS {
                thread::sleep(GRACE);
                continue;
            }
            let stored = Self {
                path: path.to_owned(),
                digest: Digest::of(&content),
                rights: Some(FileRights::of(&file, &metadata)),
                device: device_of(&fs::metadata(folder_of(&target))?),
            };
            return Ok((content, stored));
        }
    }

    /// The file that was just created with this content.
    pub(crate) fn created(path: &Path, content: &[u8]) -> Self {
        let folder = fs::metadata(folder_of(path));
        Self {
            path: path.to_owned(),
            digest: Digest::of(content),
            rights: None,
            device: folder.ok().and_then(|folder| device_of(&folder)),
        }
    }

    /// The name of the file. It changes with [`Written::Beside`].
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// From now on, the folder seems to be on another device.
    #[cfg(test)]
    pub(super) fn move_to_another_device(&mut self) {
        self.device = self.device.map(|device| device + 1);
    }

    /// Whether the file on the medium is still the known one.
    ///
    /// # Errors
    ///
    /// [`io::ErrorKind::NotFound`] if the folder is gone as well.
    pub(crate) fn look(&self) -> io::Result<FileState> {
        let target = follow_links(&self.path)?;
        Ok(match compare(&target, &self.digest) {
            Found::Same(_) => FileState::Unchanged,
            Found::Changed => FileState::Changed,
            Found::Missing => {
                self.check_folder(&target)?;
                FileState::Missing
            }
        })
    }

    /// Writes a new content. See the description of the module for the steps.
    ///
    /// # Errors
    ///
    /// The errors of the system. The file on the medium is complete in every
    /// case. It is the old one, except if only the last step has failed: then
    /// it is the new one, but could be the old one again after a power
    /// failure. The caller tries again.
    pub(crate) fn write(&mut self, content: &[u8], watch: Watch<'_>) -> io::Result<Written> {
        let target = follow_links(&self.path)?;
        self.prepare(&target)?;
        let mut new = Temporary::write(&target, content, self.rights.as_ref(), watch)?;
        let written = self.place(&mut new, &target, watch)?;
        // From here on the new file has its name, whatever happens next.
        self.digest = Digest::of(content);
        if let Written::Beside(path) = &written {
            self.path.clone_from(path);
        }
        watch(Step::FlushFolder)?;
        sync_folder(folder_of(&target))?;
        Ok(written)
    }

    /// Looks at the file before anything is written, so that a save that
    /// cannot succeed ends early.
    fn prepare(&mut self, target: &Path) -> io::Result<()> {
        match open_file(target) {
            Ok(Some(file)) => {
                check_writable(target)?;
                self.rights = Some(FileRights::of(&file, &file.metadata()?));
                Ok(())
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => self.check_folder(target),
            // Something else, or a file that cannot be read. It is not
            // replaced, but the new content can lie beside it.
            _ => Ok(()),
        }
    }

    /// Checks that the folder of a missing file is the one in which the file
    /// was.
    ///
    /// If a drive is not connected, the folder where it otherwise appears is
    /// often still there, empty. A file that is written there disappears
    /// under the drive as soon as that is back.
    fn check_folder(&self, target: &Path) -> io::Result<()> {
        let device = device_of(&fs::metadata(folder_of(target))?);
        if device.is_some() && device == self.device {
            Ok(())
        } else {
            Err(io::ErrorKind::NotFound.into())
        }
    }

    fn place(&self, new: &mut Temporary, target: &Path, watch: Watch<'_>) -> io::Result<Written> {
        for round in 0..ROUNDS {
            watch(Step::Compare)?;
            let found = compare(target, &self.digest);
            watch(Step::Rename)?;
            match found {
                Found::Same(present) => {
                    if present.is_still(target) {
                        new.replace(target)?;
                        return Ok(Written::Replaced);
                    }
                }
                Found::Missing if round == 0 => thread::sleep(GRACE),
                Found::Missing => {
                    self.check_folder(target)?;
                    match new.place_new(target) {
                        Ok(()) => return Ok(Written::Recreated),
                        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                        Err(error) => return Err(error),
                    }
                }
                Found::Changed => break,
            }
        }
        free_name(target, beside_name, |path| new.place_new(path)).map(Written::Beside)
    }
}
