//! A file that other programs may change as well.

use std::{
    io,
    path::{Path, PathBuf},
    thread,
};

use keemesh_platform::files::{
    FileRights, check_writable, claim, device_of, is_in_use, sync_folder,
};
use keemesh_sync::fingerprint::Checksum;

use super::{
    Step, Watch,
    compare::{FileState, Found, compare, open_file},
    journal::Journal,
    names::{beside_name, folder_of, follow_links, free_name},
    reading::{GRACE, ROUNDS, read_settled},
    temporary::{Access, Temporary},
};
use crate::error::{not_agreed, of_file};

/// A file with the state in which it was read or written last.
#[derive(Debug)]
pub(crate) struct StoredFile {
    /// The name that the user has given. It can be a link and stays one.
    path: PathBuf,
    /// Its content, and what it has replaced.
    journal: Journal,
    /// The rights that the file had when it was last seen.
    rights: Option<FileRights>,
    /// The device of its folder.
    device: Option<u64>,
    /// See [`StoredFile::is_behind`].
    is_behind: bool,
}

/// What is on the medium.
#[derive(Debug)]
pub(crate) enum OnMedium {
    /// The content that was read or written last.
    Known(Vec<u8>),
    /// Another program has written this.
    Foreign(Vec<u8>),
    /// There is no such file, but its folder is there.
    Missing,
}

/// The file of another program whose content is in memory by now, see
/// [`StoredFile::accept`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct Accepted {
    pub(crate) content: Checksum,
    /// Whether the file is of version 3. Then it may not be replaced without the
    /// consent of the user (KDBX-02).
    pub(crate) is_old_format: bool,
    /// Whether the database has more, see [`StoredFile::is_behind`].
    pub(crate) is_behind: bool,
}

/// What happens if another program has changed the file.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Otherwise {
    /// The new content gets a name beside it.
    Beside,
    /// Nothing.
    Nothing,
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
        let read = read_settled(&target, limit, &|| Ok(()), other)?;
        let stored = Self {
            path: path.to_owned(),
            journal: Journal::new(Checksum::of(&read.content)),
            rights: Some(FileRights::of(&read.file, &read.metadata)),
            device: device_of(folder_of(&target))?,
            is_behind: false,
        };
        Ok((read.content, stored))
    }

    /// The file that was just created with this content.
    pub(crate) fn created(path: &Path, content: &[u8]) -> Self {
        Self::with_content(path, Checksum::of(content))
    }

    /// A file that was seen with this content.
    pub(crate) fn with_content(path: &Path, content: Checksum) -> Self {
        Self {
            path: path.to_owned(),
            journal: Journal::new(content),
            rights: None,
            device: device_of(folder_of(path)).ok().flatten(),
            is_behind: false,
        }
    }

    /// The file goes on in `copy`, which has the same content. What this file has
    /// replaced counts for the copy as well: it has everything that was in it.
    ///
    /// `None` if the contents are not the same.
    pub(crate) fn go_on_in(&self, copy: Self) -> Option<Self> {
        let is_same = self.journal.present() == copy.journal.present();
        is_same.then(|| Self {
            journal: self.journal.fork(),
            ..copy
        })
    }

    /// The name of the file. It changes with [`Written::Beside`].
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Whether the file has this name and was last seen with this content.
    pub(super) fn is_known(&self, name: &Path, checksum: Checksum) -> bool {
        self.path == name && self.journal.present() == checksum
    }

    /// The content that was read or written last.
    pub(crate) fn content(&self) -> Checksum {
        self.journal.present()
    }

    /// What this file has replaced.
    pub(crate) fn journal(&self) -> &Journal {
        &self.journal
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
    /// [`io::ErrorKind::NotFound`] if the folder is gone as well. Another program
    /// can have [the file for itself](is_in_use).
    pub(crate) fn look(&self) -> io::Result<FileState> {
        let target = follow_links(&self.path)?;
        Ok(match compare(&target, self.journal.present()) {
            Found::Same(_) => FileState::Unchanged,
            Found::Changed => FileState::Changed,
            Found::Missing => {
                self.check_folder(&target)?;
                FileState::Missing
            }
            Found::InUse(error) => return Err(error),
        })
    }

    /// Reads what is on the medium. At most `limit` bytes and one more are read.
    ///
    /// # Errors
    ///
    /// The errors of the system, [`io::ErrorKind::NotFound`] if the folder is
    /// gone as well.
    pub(crate) fn on_medium(&self, limit: u64) -> io::Result<OnMedium> {
        self.on_medium_after(limit, || thread::sleep(GRACE))
    }

    /// A missing file is looked for again after `wait`.
    pub(super) fn on_medium_after(&self, limit: u64, wait: impl FnOnce()) -> io::Result<OnMedium> {
        let target = follow_links(&self.path)?;
        let read = || read_settled(&target, limit, &|| Ok(()), &|| {});
        let is_missing = |read: &io::Result<_>| matches!(read, Err(error) if error.kind() == io::ErrorKind::NotFound);
        let mut result = read();
        if is_missing(&result) {
            wait();
            result = read();
        }
        if is_missing(&result) {
            self.check_folder(&target)?;
            return Ok(OnMedium::Missing);
        }
        let content = result?.content;
        Ok(if Checksum::of(&content) == self.journal.present() {
            OnMedium::Known(content)
        } else {
            OnMedium::Foreign(content)
        })
    }

    /// Whether the file comes from another program and lacks something that the
    /// database had when it was merged. Until the next write it has no state of the
    /// database at all, whatever number says that older ones are not needed any more.
    pub(crate) fn is_behind(&self) -> bool {
        self.is_behind
    }

    /// Takes the content that another program has written for the known one, so
    /// that the next write replaces it. The caller has everything that is in it.
    ///
    /// Returns `false` and changes nothing if the file has got another name than
    /// `path` in the meantime.
    pub(crate) fn accept(&mut self, path: &Path, file: Accepted) -> bool {
        let is_it = self.path == path;
        if is_it {
            self.journal.note_other(file.content, file.is_old_format);
            self.is_behind = file.is_behind;
        }
        is_it
    }

    /// Writes a new content. See the description of the module for the steps.
    ///
    /// # Errors
    ///
    /// [`not_agreed`] if the file is of version 3 and may not become another one: then
    /// nothing is written at all, not even beside it. Otherwise
    /// the errors of the system, also if another program does not let go of [the
    /// file](is_in_use). The file on the medium is complete in every
    /// case. It is the old one, except if only the last step has failed: then
    /// it is the new one, but could be the old one again after a power
    /// failure. The caller tries again.
    pub(crate) fn write(&mut self, content: &[u8], watch: Watch<'_>) -> io::Result<Written> {
        let written = self.write_or(content, Otherwise::Beside, watch)?;
        // There is always a name beside the file or an error.
        written.ok_or_else(|| io::ErrorKind::Other.into())
    }

    /// Like [`StoredFile::write`], and returns `None` if another program has
    /// changed the file. Nothing has happened then.
    ///
    /// # Errors
    ///
    /// Those of [`StoredFile::write`].
    pub(crate) fn write_if_known(
        &mut self,
        content: &[u8],
        watch: Watch<'_>,
    ) -> io::Result<Option<Written>> {
        self.write_or(content, Otherwise::Nothing, watch)
    }

    fn write_or(
        &mut self,
        content: &[u8],
        otherwise: Otherwise,
        watch: Watch<'_>,
    ) -> io::Result<Option<Written>> {
        let target = follow_links(&self.path)?;
        if self.journal.needs_consent() {
            return self.refuse(&target, otherwise);
        }
        self.prepare(&target)?;
        let access = self.rights.as_ref().map_or(Access::Private, Access::Like);
        let mut new = Temporary::write(&target, content, access, watch)?;
        let Some(written) = self.place(&mut new, &target, otherwise, watch)? else {
            return Ok(None);
        };
        // From here on the new file has its name, whatever happens next.
        let checksum = Checksum::of(content);
        self.is_behind = false;
        match &written {
            Written::Replaced => self.journal.note_replaced(checksum),
            Written::Recreated => self.journal.note_other(checksum, false),
            Written::Beside(path) => {
                self.journal.note_other(checksum, false);
                self.path.clone_from(path);
            }
        }
        watch(Step::FlushFolder)?;
        sync_folder(folder_of(&target))?;
        Ok(Some(written))
    }

    /// The end of a write that the user has not agreed to (KDBX-02). Every way to the
    /// file leads through here, so that none of them can forget to ask.
    ///
    /// What another program has written is found as always: it comes into memory
    /// before anybody is asked, and it can be of version 4 again.
    fn refuse(&self, target: &Path, otherwise: Otherwise) -> io::Result<Option<Written>> {
        match compare(target, self.journal.present()) {
            Found::Changed if otherwise == Otherwise::Nothing => Ok(None),
            Found::InUse(error) => Err(error),
            _ => Err(not_agreed()),
        }
    }

    /// Looks at the file before anything is written, so that a save that
    /// cannot succeed ends early.
    fn prepare(&mut self, target: &Path) -> io::Result<()> {
        match open_file(target) {
            Ok(Some(file)) => {
                check_writable(target).map_err(of_file)?;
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
        let device = device_of(folder_of(target))?;
        if device.is_some() && device == self.device {
            Ok(())
        } else {
            Err(io::ErrorKind::NotFound.into())
        }
    }

    fn place(
        &self,
        new: &mut Temporary,
        target: &Path,
        otherwise: Otherwise,
        watch: Watch<'_>,
    ) -> io::Result<Option<Written>> {
        for round in 0..ROUNDS {
            let _claim = claim(target);
            watch(Step::Compare)?;
            let found = compare(target, self.journal.present());
            watch(Step::Rename)?;
            match found {
                Found::Same(present) => {
                    let replaced = present.is_still(target).and_then(|is_still| {
                        if is_still {
                            new.replace(target)?;
                        }
                        Ok(is_still)
                    });
                    match replaced {
                        Ok(true) => return Ok(Some(Written::Replaced)),
                        Ok(false) => {}
                        // It may be about to change the file, so that is
                        // compared again afterwards.
                        Err(error) if is_in_use(&error) && round + 1 < ROUNDS => {
                            thread::sleep(GRACE);
                        }
                        Err(error) => return Err(error),
                    }
                }
                Found::Missing if round == 0 => thread::sleep(GRACE),
                Found::Missing => {
                    self.check_folder(target)?;
                    match new.place_new(target) {
                        Ok(()) => return Ok(Some(Written::Recreated)),
                        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                        Err(error) => return Err(error),
                    }
                }
                Found::Changed => break,
                // Not even that is known, and the comparison has waited already.
                Found::InUse(error) => return Err(error),
            }
        }
        if otherwise == Otherwise::Nothing {
            return Ok(None);
        }
        let beside = free_name(target, beside_name, |path| new.place_new(path))?;
        Ok(Some(Written::Beside(beside)))
    }
}
