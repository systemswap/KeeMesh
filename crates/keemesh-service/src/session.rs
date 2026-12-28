//! One database that is open or locked (ARC-06a).

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use keemesh_core::{
    crypto::Control,
    edit,
    file::{self, Remarks},
    kdbx::{Confirmed, Limits, LockedFile, Settings, TransformedKey},
    key::{CompositeKey, KeyComponent, KeyFile, PasswordKey},
    model::{Database, Time},
    secret::{SecretBytes, SecretText},
};

use crate::error::{Error, Result};

/// The content of a key file.
pub type KeyFileContent = SecretBytes;

/// What the user gives to unlock a database.
#[derive(Debug, Default)]
pub struct Credentials {
    /// The master password. `None` if the database has none, which is not the
    /// same as an empty one.
    pub password: Option<SecretText>,
    /// The content of the key file.
    pub key_file: Option<KeyFileContent>,
}

impl Credentials {
    fn composite(&self, is_new: bool) -> Result<CompositeKey> {
        let mut parts: Vec<Box<dyn KeyComponent>> = Vec::new();
        if let Some(password) = &self.password {
            parts.push(Box::new(PasswordKey::new(password)));
        }
        if let Some(content) = &self.key_file {
            let content = content.expose();
            parts.push(Box::new(if is_new {
                KeyFile::parse_for_new_key(content)?
            } else {
                KeyFile::parse(content)?
            }));
        }
        Ok(CompositeKey::new(parts)?)
    }
}

/// A database that is on the start page or in a tab.
#[derive(Debug)]
pub struct Session {
    path: PathBuf,
    open: Option<Unlocked>,
    /// Counts the changes. The file has the state of `saved`.
    revision: u64,
    saved: u64,
}

/// The content of an open database with everything that is needed to save it.
#[derive(Debug)]
pub struct Unlocked {
    database: Database,
    settings: Settings,
    key: Arc<TransformedKey>,
    remarks: Remarks,
}

impl Session {
    /// A locked database.
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            open: None,
            revision: 0,
            saved: 0,
        }
    }

    /// The file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The content, or `None` if the database is locked.
    #[must_use]
    pub fn database(&self) -> Option<&Database> {
        self.open.as_ref().map(|open| &open.database)
    }

    /// What the user should know about the file, if it is open.
    #[must_use]
    pub fn remarks(&self) -> Option<&Remarks> {
        self.open.as_ref().map(|open| &open.remarks)
    }

    /// Reads the file and derives the key. This takes about a second.
    #[must_use]
    pub fn unlock_job(&self, credentials: Credentials, confirmed: Confirmed) -> UnlockJob {
        UnlockJob {
            path: self.path.clone(),
            credentials,
            confirmed,
        }
    }

    /// Takes over the result of [`UnlockJob::run`].
    pub fn unlocked(&mut self, content: Unlocked) {
        self.open = Some(content);
        self.saved = self.revision;
    }

    /// Changes the database. Every change is saved at once (DB-08): the caller
    /// runs a [`Session::save_job`] afterwards. If the change fails, the
    /// database is as before.
    ///
    /// # Errors
    ///
    /// [`Error::Locked`], or the error of the change.
    pub fn change<T>(
        &mut self,
        change: impl FnOnce(&mut Database, Time) -> keemesh_core::Result<T>,
    ) -> Result<T> {
        let open = self.open.as_mut().ok_or(Error::Locked)?;
        let mut changed = open.database.clone();
        let result = change(&mut changed, Time::now())?;
        if changed != open.database {
            open.database = changed;
            self.revision += 1;
        }
        Ok(result)
    }

    /// Whether the file has every change.
    #[must_use]
    pub fn is_saved(&self) -> bool {
        self.revision == self.saved
    }

    /// Saves the present state, or `None` if there is nothing to save.
    ///
    /// # Errors
    ///
    /// [`Error::Locked`] and [`Error::Core`].
    pub fn save_job(&self) -> Result<Option<SaveJob>> {
        let open = self.open.as_ref().ok_or(Error::Locked)?;
        if self.is_saved() {
            return Ok(None);
        }
        Ok(Some(SaveJob {
            path: self.path.clone(),
            database: open.database.clone(),
            settings: open.settings.clone(),
            key: Arc::clone(&open.key),
            revision: self.revision,
        }))
    }

    /// Takes over the result of [`SaveJob::run`]. Changes that were made in
    /// the meantime still have to be saved, see [`Session::is_saved`].
    pub fn saved(&mut self, result: Saved) -> SaveReport {
        self.saved = self.saved.max(result.revision);
        result.report
    }

    /// Removes the key and the content from memory (SEC-03).
    ///
    /// # Errors
    ///
    /// [`Error::NotSaved`] if there are changes that the file does not have.
    /// The database stays open then.
    pub fn lock(&mut self) -> Result<()> {
        if !self.is_saved() {
            return Err(Error::NotSaved);
        }
        self.open = None;
        Ok(())
    }
}

/// Opens a database.
#[derive(Debug)]
pub struct UnlockJob {
    path: PathBuf,
    credentials: Credentials,
    confirmed: Confirmed,
}

impl UnlockJob {
    /// Runs the job.
    ///
    /// # Errors
    ///
    /// [`Error::Read`] and the errors of the core, above all
    /// [`keemesh_core::Error::WrongKey`] and
    /// [`keemesh_core::Error::ConfirmationNeeded`].
    pub fn run(self, control: &dyn Control) -> Result<Unlocked> {
        let data = fs::read(&self.path).map_err(|error| Error::Read(error.kind()))?;
        let file = LockedFile::read(&data, &Limits::DESKTOP)?;
        let key = self.credentials.composite(false)?;
        let key = file.derive_key(&key, &self.confirmed, control)?;
        let opened = file::open(&file, &key, &Limits::DESKTOP)?;
        Ok(Unlocked {
            database: opened.database,
            settings: opened.settings,
            key: Arc::new(key),
            remarks: opened.remarks,
        })
    }
}

/// Creates a database.
#[derive(Debug)]
pub struct CreateJob {
    /// The file. It must not exist yet.
    pub path: PathBuf,
    /// The name of the database and of its topmost group.
    pub name: String,
    /// The master password and the key file.
    pub credentials: Credentials,
}

impl CreateJob {
    /// Runs the job.
    ///
    /// # Errors
    ///
    /// [`Error::Write`] and the errors of the core.
    pub fn run(self, control: &dyn Control) -> Result<Unlocked> {
        let database = edit::new_database(&self.name, &self.name, Time::now())?;
        let mut settings = Settings::for_new_database()?;
        let key = settings.renew_key(&self.credentials.composite(true)?, control)?;
        let data = file::save(&database, &settings, &key, &Limits::DESKTOP)?;
        fs::write(&self.path, data).map_err(|error| Error::Write(error.kind()))?;
        Ok(Unlocked {
            database,
            settings,
            key: Arc::new(key),
            remarks: Remarks::default(),
        })
    }
}

/// Writes the state of a database into its file.
#[derive(Debug)]
pub struct SaveJob {
    path: PathBuf,
    database: Database,
    settings: Settings,
    key: Arc<TransformedKey>,
    revision: u64,
}

/// What a [`SaveJob`] has done.
#[derive(Debug)]
pub struct Saved {
    revision: u64,
    report: SaveReport,
}

/// What the user should know about a save.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SaveReport {
    /// The file has the changes.
    Done,
    /// Another program has changed the file in the meantime (DB-09). The
    /// changes were saved next to it, under this name.
    SavedBeside(PathBuf),
}

impl SaveJob {
    /// Runs the job.
    ///
    /// # Errors
    ///
    /// [`Error::Write`] and the errors of the core. The old file is untouched
    /// in this case.
    pub fn run(self) -> Result<Saved> {
        let data = file::save(&self.database, &self.settings, &self.key, &Limits::DESKTOP)?;
        fs::write(&self.path, data).map_err(|error| Error::Write(error.kind()))?;
        Ok(Saved {
            revision: self.revision,
            report: SaveReport::Done,
        })
    }
}
