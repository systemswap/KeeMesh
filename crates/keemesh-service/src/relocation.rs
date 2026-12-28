//! Moving the file of an open database to another place.
//!
//! At every moment there is a complete file under the name that the
//! configuration has, also if the program or the computer ends:
//!
//! 1. [`Session::relocate_job`] copies the file to the new place, where nothing
//!    may be, reads the copy back, opens it and compares it with the database.
//!    The present file is only read.
//! 2. [`Session::relocated`] goes on with the copy, and [`Config::relocate`]
//!    with everything that is remembered. The configuration is written now.
//! 3. Only then the user is asked what is to become of the [`Former`] file. It is
//!    deleted only if it still has the content that was copied.
//!
//! [`Session::relocate_job`]: crate::Session::relocate_job
//! [`Session::relocated`]: crate::Session::relocated
//! [`Config::relocate`]: crate::config::Config::relocate

use std::{
    fmt, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use keemesh_core::{
    crypto::NoControl,
    kdbx::{Confirmed, Limits},
    model::Database,
};
use keemesh_platform::{
    AppPaths,
    files::{is_kept_in_sync, is_same_file},
};
use keemesh_sync::fingerprint::Checksum;

use crate::{
    error::{Error, Result},
    keys::KeyRing,
    removal::{DeleteJob, RemovableFile, RemovalJob, TrashJob, WithoutTrash},
    storage::{
        Candidate, FileState, Latest, OnMedium, StoredFile, Watch, check_folder_of, create_folder,
        create_new, delete_for_ever, no_watch, suggest_free,
    },
};

/// A name in the same folder that nobody has, if there is a file with this one.
/// Whoever writes the file looks again.
#[must_use]
pub fn free_name(file: &Path) -> PathBuf {
    suggest_free(file)
}

/// Copies the file of a database to another place.
pub struct RelocateJob {
    pub(crate) from: PathBuf,
    pub(crate) to: PathBuf,
    /// The content of the present file.
    pub(crate) database: Arc<Database>,
    pub(crate) keys: Arc<KeyRing>,
    pub(crate) file: Arc<Latest<StoredFile>>,
    /// The files at the sync targets of all databases.
    pub(crate) targets: Vec<PathBuf>,
}

/// A copy that is proven, for [`crate::Session::relocated`].
pub struct Relocated {
    pub(crate) file: Arc<Latest<StoredFile>>,
    pub(crate) path: PathBuf,
    pub(crate) former: Former,
}

/// The file in which the database was before it was moved.
pub struct Former {
    pub(crate) path: PathBuf,
    pub(crate) new_path: PathBuf,
    pub(crate) file: Arc<Latest<StoredFile>>,
    /// What was copied.
    pub(crate) content: Checksum,
    is_shared: bool,
}

/// Without any name or path.
macro_rules! debug_without_paths {
    ($($name:ident),*) => {
        $(impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        })*
    };
}
debug_without_paths!(RelocateJob, Relocated, Former);

impl RelocateJob {
    /// Runs the job. A file that exists is never replaced, also if it appears
    /// while the job runs, and nothing is done to the present one.
    ///
    /// The data folder of the program is created if the file is to lie right in
    /// it. Any other folder that is missing is a mistake in the path.
    ///
    /// # Errors
    ///
    /// The database goes on in its present file, and the copy is deleted.
    ///
    /// * [`Error::Changed`] if another program has changed the present file.
    /// * [`Error::Read`] if it is missing or cannot be read.
    /// * [`Error::IsSyncTarget`] if a sync target is at the new place.
    /// * [`Error::Write`] and the errors of the core for the new file.
    pub fn run_in(self, paths: &AppPaths) -> Result<Relocated> {
        self.run_with(paths, &no_watch)
    }

    pub(crate) fn run_with(self, paths: &AppPaths, watch: Watch<'_>) -> Result<Relocated> {
        let of_new = |error| Error::write(&error);
        if self.to.parent() == Some(&paths.data) {
            create_folder(&paths.data).map_err(of_new)?;
        }
        check_folder_of(&self.to).map_err(of_new)?;
        for target in &self.targets {
            // A target that cannot be looked at is compared by its name.
            if is_same_file(&self.to, target).unwrap_or(self.to == *target) {
                return Err(Error::IsSyncTarget);
            }
        }
        // No save of this database runs from here to the end.
        let (new, content) = self.file.settle(|present, number| {
            let (new, content) = self.copy(present, watch)?;
            Ok::<_, Error>((Latest::with(new, *number), content))
        })?;
        let is_target = |target: &PathBuf| is_same_file(&self.from, target).unwrap_or(false);
        Ok(Relocated {
            file: Arc::new(new),
            path: self.to.clone(),
            former: Former {
                is_shared: is_kept_in_sync(&self.from) || self.targets.iter().any(is_target),
                path: self.from,
                new_path: self.to,
                file: self.file,
                content,
            },
        })
    }

    fn copy(&self, present: &StoredFile, watch: Watch<'_>) -> Result<(StoredFile, Checksum)> {
        if present.path() != self.from {
            return Err(Error::Changed);
        }
        let limit = Limits::DESKTOP.file_size;
        let on_medium = present
            .on_medium(limit)
            .map_err(|error| Error::read(&error))?;
        let bytes = match on_medium {
            OnMedium::Known(bytes) => bytes,
            OnMedium::Foreign(_) => return Err(Error::Changed),
            OnMedium::Missing => return Err(Error::Read(io::ErrorKind::NotFound)),
        };
        create_new(&self.to, &bytes, watch).map_err(|error| Error::write(&error))?;
        let proven = self.prove(present, &bytes, watch);
        if proven.is_err() {
            delete_copy(&self.to, Checksum::of(&bytes));
        }
        Ok((proven?, Checksum::of(&bytes)))
    }

    /// Opens the copy like every other file and compares it with the database.
    /// The present file has to be unchanged at the end: what another program has
    /// saved there meanwhile would be missing in the copy.
    fn prove(&self, present: &StoredFile, bytes: &[u8], watch: Watch<'_>) -> Result<StoredFile> {
        let not_proven = Error::Write(io::ErrorKind::InvalidData);
        watch(crate::storage::Step::Loaded).map_err(|error| Error::write(&error))?;
        let read = StoredFile::read(&self.to, Limits::DESKTOP.file_size);
        let (copied, new) = read.map_err(|error| Error::write(&error))?;
        if copied != bytes {
            return Err(not_proven);
        }
        // The key is at hand, so nothing expensive has to be confirmed.
        let opened = self.keys.open(&copied, &Confirmed::nothing(), &NoControl)?;
        if opened.content.database != *self.database {
            return Err(not_proven);
        }
        watch(crate::storage::Step::Compare).map_err(|error| Error::write(&error))?;
        match present.look().map_err(|error| Error::read(&error))? {
            FileState::Unchanged => present.go_on_in(new).ok_or(not_proven),
            FileState::Changed => Err(Error::Changed),
            FileState::Missing => Err(Error::Read(io::ErrorKind::NotFound)),
        }
    }
}

/// Deletes a copy that nobody needs, if it is still one. What another program
/// has made of it stays.
fn delete_copy(path: &Path, content: Checksum) {
    if let Ok(file) = Candidate::find(path)
        && file.has(content)
    {
        let _ = file.delete(delete_for_ever);
    }
}

impl Relocated {
    /// Deletes the copy, because the database does not go on in it.
    pub fn undo(self) {
        delete_copy(&self.path, self.former.content);
    }
}

impl Former {
    /// The former file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The file in which the database is now.
    #[must_use]
    pub fn new_path(&self) -> &Path {
        &self.new_path
    }

    /// Whether other devices may use this file: it lies in a folder that a sync
    /// program keeps in sync, or is the sync target of a database.
    #[must_use]
    pub fn is_shared(&self) -> bool {
        self.is_shared
    }

    /// Looks at the file before the user is asked whether it is to be deleted.
    /// Only after the configuration with the new place is written.
    ///
    /// The job ends with [`Error::Changed`] if the file has another content than
    /// the one that was copied. The following steps look again.
    #[must_use]
    pub fn removal_job(&self) -> RemovalJob {
        let copied = StoredFile::with_content(&self.path, self.content);
        RemovalJob {
            path: self.path.clone(),
            known: Some(Arc::new(Latest::new(copied))),
        }
    }

    /// Moves the file to the trash after the user has agreed.
    ///
    /// # Errors
    ///
    /// [`Error::Changed`] if the user was asked for another file.
    pub fn trash_job(&self, file: RemovableFile) -> Result<TrashJob> {
        if file.belongs_to(&self.path) {
            Ok(TrashJob(file))
        } else {
            Err(Error::Changed)
        }
    }

    /// Deletes the file for ever after the user has agreed to that as well.
    ///
    /// # Errors
    ///
    /// Those of [`Former::trash_job`].
    pub fn delete_job(&self, file: WithoutTrash) -> Result<DeleteJob> {
        if file.belongs_to(&self.path) {
            Ok(DeleteJob(file))
        } else {
            Err(Error::Changed)
        }
    }
}

#[cfg(test)]
mod tests;
