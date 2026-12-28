//! Deleting the file of a database that the user takes out of the list, if
//! they ask for it (DB-10).
//!
//! A file goes to the trash, from where the user can bring it back. Only if
//! there is no trash for it, it can be deleted for ever, after a second
//! question. The types lead through these steps, so that none is left out:
//!
//! 1. [`Session::removal_job`] looks at the file. The question of the user
//!    interface names it, and [`Removal`] says whether it lies behind a link.
//! 2. [`Session::trash_job`] locks the database and moves the file to the
//!    trash. It ends with [`Removed::WithoutTrash`] if that is not possible.
//! 3. [`Session::delete_job`] takes this answer and deletes the file.
//!
//! Each step looks again whether the file still has the content that it had
//! when the user was asked. Nothing is deleted otherwise.
//!
//! [`Session::removal_job`]: crate::Session::removal_job
//! [`Session::trash_job`]: crate::Session::trash_job
//! [`Session::delete_job`]: crate::Session::delete_job

use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

use keemesh_platform::Trash;

use crate::{
    error::{Error, Result},
    storage::{Candidate, Latest, NotDeleted, StoredFile, delete_for_ever},
};

/// Looks at the file that the user wants to delete.
#[derive(Debug)]
pub struct RemovalJob {
    pub(crate) path: PathBuf,
    /// The file as the session knows it, if the database is open.
    pub(crate) known: Option<Arc<Latest<StoredFile>>>,
}

/// What the user has to be asked before the file is deleted.
#[derive(Debug)]
pub enum Removal {
    /// Whether the file is to be moved to the trash.
    File(RemovableFile),
    /// Whether also the file behind the link is to be moved there. The name of
    /// the database is only a link to it, and others can use it as well.
    BehindLink(LinkedFile),
}

/// A file that is moved to the trash if the user agrees.
#[derive(Debug)]
pub struct RemovableFile {
    candidate: Candidate,
    known: Option<Arc<Latest<StoredFile>>>,
}

/// A file behind a link.
#[derive(Debug)]
pub struct LinkedFile(RemovableFile);

/// A file that no trash takes. Whoever deletes it cannot bring it back.
#[derive(Debug)]
pub struct WithoutTrash(RemovableFile);

/// What became of the file.
#[derive(Debug)]
#[must_use]
pub enum Removed {
    /// It is in the trash.
    InTrash,
    /// It is where it was, because no trash takes it. The user can decide to
    /// delete it for ever.
    WithoutTrash(WithoutTrash),
}

impl RemovalJob {
    /// Runs the job. Nothing happens to the file.
    ///
    /// # Errors
    ///
    /// * [`Error::Read`] with [`io::ErrorKind::NotFound`] if there is no file
    ///   any more, or with another kind if it is a folder or cannot be read.
    /// * [`Error::Changed`] if the database is open and another program has
    ///   changed the file since it was read or written last.
    /// * [`Error::Delete`] if it is protected against changes.
    pub fn run(self) -> Result<Removal> {
        let candidate = Candidate::find(&self.path).map_err(|error| Error::read(&error))?;
        let is_link = candidate.link().is_some();
        let file = RemovableFile {
            candidate,
            known: self.known,
        };
        file.as_known(|_| ())?;
        let writable = file.candidate.check_writable();
        writable.map_err(|error| Error::Delete(error.kind()))?;
        Ok(if is_link {
            Removal::BehindLink(LinkedFile(file))
        } else {
            Removal::File(file)
        })
    }
}

impl RemovableFile {
    /// The file. The question names it.
    #[must_use]
    pub fn path(&self) -> &Path {
        self.candidate.path()
    }

    /// When the file was changed the last time. It helps the user to recognise
    /// a file that another device has changed since they last opened it.
    #[must_use]
    pub fn modified(&self) -> Option<SystemTime> {
        self.candidate.modified()
    }

    /// Whether this is the file of a session with this name.
    pub(crate) fn belongs_to(&self, path: &Path) -> bool {
        self.candidate.link().unwrap_or(self.candidate.path()) == path
    }

    /// Runs `act` if the session, as far as it knows the file, knows it as it
    /// is here. No save of this database runs at the same time.
    fn as_known<T>(&self, act: impl FnOnce(&Candidate) -> T) -> Result<T> {
        let Some(known) = &self.known else {
            return Ok(act(&self.candidate));
        };
        known.look(|known| {
            if self.candidate.is(known) {
                Ok(act(&self.candidate))
            } else {
                Err(Error::Changed)
            }
        })
    }

    fn delete(
        &self,
        delete: impl FnOnce(&Path, &File) -> io::Result<()>,
    ) -> Result<(), NotDeleted> {
        let deleted = self.as_known(|candidate| candidate.delete(delete));
        deleted.unwrap_or(Err(NotDeleted::Changed))
    }
}

impl LinkedFile {
    /// The name of the database.
    #[must_use]
    pub fn link(&self) -> &Path {
        let candidate = &self.0.candidate;
        candidate.link().unwrap_or(candidate.path())
    }

    /// The file to which it leads. The question names both.
    #[must_use]
    pub fn path(&self) -> &Path {
        self.0.path()
    }

    /// The user wants to delete the file itself. The link stays, and works
    /// again if they bring the file back.
    #[must_use]
    pub fn follow(self) -> RemovableFile {
        self.0
    }
}

impl WithoutTrash {
    /// The file. The second question names it.
    #[must_use]
    pub fn path(&self) -> &Path {
        self.0.path()
    }

    pub(crate) fn belongs_to(&self, path: &Path) -> bool {
        self.0.belongs_to(path)
    }
}

/// Moves a file to the trash.
#[derive(Debug)]
pub struct TrashJob(pub(crate) RemovableFile);

impl TrashJob {
    /// Runs the job. [`keemesh_platform::system_trash`] is the trash of the
    /// desktop.
    ///
    /// # Errors
    ///
    /// The file is where it was.
    ///
    /// * [`Error::Changed`] if it is not the one any more for which the user
    ///   was asked. [`crate::Session::removal_job`] starts anew.
    /// * [`Error::Delete`] if the user may not change it.
    pub fn run(self, trash: &dyn Trash) -> Result<Removed> {
        match self.0.delete(|path, file| trash.take(path, file)) {
            Ok(()) => Ok(Removed::InTrash),
            Err(NotDeleted::Failed(_)) => Ok(Removed::WithoutTrash(WithoutTrash(self.0))),
            Err(error) => Err(error.into()),
        }
    }
}

/// Deletes a file for ever.
#[derive(Debug)]
pub struct DeleteJob(pub(crate) WithoutTrash);

impl DeleteJob {
    /// Runs the job.
    ///
    /// # Errors
    ///
    /// Those of [`TrashJob::run`], and [`Error::Delete`] if the file cannot be
    /// deleted. It is where it was.
    pub fn run(self) -> Result<()> {
        let WithoutTrash(file) = self.0;
        Ok(file.delete(delete_for_ever)?)
    }
}

impl From<NotDeleted> for Error {
    fn from(error: NotDeleted) -> Self {
        match error {
            NotDeleted::Changed => Self::Changed,
            NotDeleted::Refused(error) | NotDeleted::Failed(error) => Self::Delete(error.kind()),
        }
    }
}

#[cfg(test)]
mod tests;
