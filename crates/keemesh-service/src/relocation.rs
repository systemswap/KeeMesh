//! Moving the file of an open database to another place.
//!
//! At every moment there is a complete file under the name that the
//! configuration has, also if the program or the computer ends:
//!
//! 1. [`Session::relocate_job`] copies the file to the new place, where nothing
//!    may be, reads the copy back, opens it and compares it with the database.
//!    The present file is only read.
//! 2. [`Session::relocated`] goes on with the copy, and [`Config::relocated`]
//!    with everything that is remembered. The configuration is written now, with
//!    the new place and the former file.
//! 3. Only then the user is asked what is to become of the [`Former`] file. It is
//!    deleted only if it still has the content that was copied. If the program ends
//!    before there is an answer, the question comes again when the database is
//!    opened the next time, see [`Config::formers`].
//!
//! [`Session::relocate_job`]: crate::Session::relocate_job
//! [`Session::relocated`]: crate::Session::relocated
//! [`Config::relocated`]: crate::config::Config::relocated
//! [`Config::formers`]: crate::config::Config::formers

mod former;

use std::{
    fmt, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use keemesh_core::{
    crypto::NoControl,
    kdbx::{Confirmed, Limits},
    merge,
    model::Database,
};
use keemesh_platform::{
    AppPaths,
    files::{create_private_folder, is_same_file},
};
use keemesh_sync::fingerprint::Checksum;

use crate::{
    error::{Error, Result},
    keys::KeyRing,
    storage::{
        Candidate, FileState, Latest, OnMedium, StoredFile, Watch, check_folder_of, create_new,
        delete_for_ever, no_watch, suggest_free,
    },
};

pub use former::{Former, FormerJob, FormerState};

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
debug_without_paths!(RelocateJob, Relocated, Former, FormerJob);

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
            create_private_folder(&paths.data).map_err(of_new)?;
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
        Ok(Relocated {
            file: Arc::new(new),
            path: self.to.clone(),
            former: Former {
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
        let opened = opened.content.database;
        if opened != *self.database && !has_the_same(&self.database, &opened) {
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

/// Whether neither of two states has anything that the other one lacks. What another
/// program has written and this one has merged is the same, although other programs put
/// the fields of an entry in another order or write down what is the default anyway.
fn has_the_same(one: &Database, other: &Database) -> bool {
    merge::merge(one, other)
        .is_ok_and(|merged| merged.local.is_empty() && merged.is_remote_complete)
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

#[cfg(test)]
mod tests;
