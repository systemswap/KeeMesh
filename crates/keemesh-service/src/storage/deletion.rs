//! Deleting a file (DB-10).

use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    time::SystemTime,
};

use keemesh_platform::files::{check_writable, claim, is_in_use, sync_folder, when_free};
use keemesh_sync::fingerprint::Checksum;

use super::{
    compare::{Found, checksum_of, compare, open_only_file},
    names::{folder_of, follow_links},
    stored::StoredFile,
};

/// A file as it was when somebody looked at it. Only in this state it is
/// deleted.
#[derive(Debug)]
pub(crate) struct Candidate {
    /// The name that the user has given. It can be a link.
    name: PathBuf,
    /// The file itself.
    target: PathBuf,
    checksum: Checksum,
    modified: Option<SystemTime>,
}

/// Why a [`Candidate`] is still there.
#[derive(Debug)]
pub(crate) enum NotDeleted {
    /// The name stands for something else now, for another content or for
    /// nothing.
    Changed,
    /// The user may not change the file.
    Refused(io::Error),
    /// The file is unchanged, but whoever should have deleted it could not.
    Failed(io::Error),
}

impl Candidate {
    /// Looks at a file.
    ///
    /// # Errors
    ///
    /// The errors of the system, [`io::ErrorKind::IsADirectory`] or
    /// [`io::ErrorKind::InvalidInput`] if it is no file.
    pub(crate) fn find(name: &Path) -> io::Result<Self> {
        let target = follow_links(name)?;
        let file = open_only_file(&target)?;
        let modified = file.metadata()?.modified().ok();
        Ok(Self {
            name: name.to_owned(),
            checksum: checksum_of(&file)?,
            target,
            modified,
        })
    }

    /// The file itself.
    pub(crate) fn path(&self) -> &Path {
        &self.target
    }

    /// The name that leads to the file, if it is a link.
    pub(crate) fn link(&self) -> Option<&Path> {
        (self.name != self.target).then_some(&*self.name)
    }

    /// When the file was changed the last time.
    pub(crate) fn modified(&self) -> Option<SystemTime> {
        self.modified
    }

    /// Checks that the user may change the file. The folder alone decides
    /// whether a file can be deleted, but whoever has protected it does not
    /// expect that.
    pub(crate) fn check_writable(&self) -> io::Result<()> {
        check_writable(&self.target)
    }

    /// Whether this is the state that was read or written last.
    pub(crate) fn is(&self, known: &StoredFile) -> bool {
        known.is_known(&self.name, self.checksum)
    }

    /// Whether this is the state with this content.
    pub(crate) fn has(&self, content: Checksum) -> bool {
        self.checksum == content
    }

    /// Lets `delete` delete the file, if it is unchanged. It gets the name of
    /// the file and the file itself, open for reading and writing. A link that
    /// leads to it stays: it works again if the user brings the file back.
    ///
    /// Between the last look and the deletion lie as few calls of the system
    /// as when a file is replaced, see the description of the module above.
    pub(crate) fn delete(
        &self,
        delete: impl FnOnce(&Path, &File) -> io::Result<()>,
    ) -> Result<(), NotDeleted> {
        let is_there = follow_links(&self.name).is_ok_and(|target| target == self.target);
        let _claim = claim(&self.target);
        let present = match compare(&self.target, self.checksum) {
            Found::Same(present) => present,
            Found::InUse(error) => return Err(NotDeleted::Failed(error)),
            Found::Changed | Found::Missing => return Err(NotDeleted::Changed),
        };
        let mut open = File::options();
        let open = open.read(true).write(true);
        let file = when_free(|| open.open(&self.target));
        let file = file.map_err(|error| match is_in_use(&error) {
            true => NotDeleted::Failed(error),
            false => NotDeleted::Refused(error),
        })?;
        if !is_there || !present.is(&file) {
            return Err(NotDeleted::Changed);
        }
        delete(&self.target, &file).map_err(NotDeleted::Failed)?;
        // Windows can keep the name of a deleted file until it is closed.
        drop(file);
        // Whoever has deleted it can be wrong.
        if present.has_name(&self.target) {
            return Err(NotDeleted::Failed(io::ErrorKind::Other.into()));
        }
        Ok(())
    }
}

/// Deletes a file for ever. For [`Candidate::delete`].
pub(crate) fn delete_for_ever(path: &Path, _: &File) -> io::Result<()> {
    fs::remove_file(path)?;
    // The file is gone. After a power failure it could be there again, which
    // is no loss.
    let _ = sync_folder(folder_of(path));
    Ok(())
}
