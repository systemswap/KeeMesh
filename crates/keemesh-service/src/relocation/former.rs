//! The file in which a database was before it moved, until the user has decided
//! what is to become of it.

use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use keemesh_platform::files::{is_kept_in_sync, is_same_file};
use keemesh_sync::fingerprint::Checksum;

use crate::{
    config::{Config, FormerFile},
    error::{Error, Result},
    removal::{DeleteJob, RemovableFile, Removal, RemovalJob, TrashJob, WithoutTrash},
    storage::{Latest, StoredFile},
};

/// The file in which the database was before it was moved.
pub struct Former {
    pub(crate) path: PathBuf,
    pub(crate) new_path: PathBuf,
    pub(crate) file: Arc<Latest<StoredFile>>,
    /// What was copied.
    pub(crate) content: Checksum,
}

/// Looks at a former file before the user is asked about it.
pub struct FormerJob {
    path: PathBuf,
    new_path: PathBuf,
    removal: RemovalJob,
    /// The files at the sync targets of all databases.
    targets: Vec<PathBuf>,
    /// The files of the other databases in the list.
    others: Vec<PathBuf>,
}

/// What there is to decide about a former file.
#[derive(Debug)]
pub enum FormerState {
    /// Nothing: there is no such file any more, or it is the one in which the
    /// database is now.
    Settled,
    /// Nothing: it has another content than the one that was copied. Somebody has
    /// written it, and what they wrote is not in the database. It stays.
    Changed,
    /// Nothing: another database of the list lies in it. It stays.
    InUse,
    /// The user has to be asked.
    Undecided {
        /// The file, if it can be deleted. A link and a file that is protected
        /// stay.
        file: Option<RemovableFile>,
        /// Whether other devices may use it: it lies in a folder that a sync
        /// program keeps in sync, or is the sync target of a database.
        is_shared: bool,
    },
}

impl Former {
    /// A former file as the configuration has it.
    pub(crate) fn noted(database: &Path, noted: &FormerFile) -> Self {
        let file = StoredFile::with_content(&noted.path, noted.content);
        Self {
            path: noted.path.clone(),
            new_path: database.to_owned(),
            file: Arc::new(Latest::new(file)),
            content: noted.content,
        }
    }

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

    /// Looks at the file before the user is asked whether it is to be deleted.
    /// Only after the configuration with the new place is written.
    ///
    /// Everything is found out anew, also if somebody was asked before: any time
    /// can have passed since. The following steps look again.
    #[must_use]
    pub fn look_job(&self, config: &Config) -> FormerJob {
        let paths = config.databases.iter().map(|database| &database.path);
        FormerJob {
            path: self.path.clone(),
            new_path: self.new_path.clone(),
            removal: self.removal_job(),
            targets: config.local_targets(),
            others: paths
                .filter(|path| **path != self.new_path)
                .cloned()
                .collect(),
        }
    }

    pub(crate) fn removal_job(&self) -> RemovalJob {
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

impl FormerJob {
    /// Runs the job. Nothing happens to the file.
    #[must_use]
    pub fn run(self) -> FormerState {
        let is_it = |other: &PathBuf| is_same_file(&self.path, other).unwrap_or(false);
        // Over a link, the present file can have the name of the former one.
        if is_it(&self.new_path) {
            return FormerState::Settled;
        }
        let file = match self.removal.run() {
            Ok(Removal::File(file)) => Some(file),
            Err(Error::Changed) => return FormerState::Changed,
            Err(Error::Read(io::ErrorKind::NotFound)) => return FormerState::Settled,
            Ok(Removal::BehindLink(_)) | Err(_) => None,
        };
        if self.others.iter().any(is_it) {
            return FormerState::InUse;
        }
        FormerState::Undecided {
            file,
            is_shared: is_kept_in_sync(&self.path) || self.targets.iter().any(is_it),
        }
    }
}
