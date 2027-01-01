//! What takes time: opening, creating and saving a database.
//!
//! A job holds everything it needs. It runs in any thread and touches no
//! session; its result is handed back to the one from which it came.

use std::{
    cell::Cell,
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

use keemesh_core::{
    crypto::Control,
    edit,
    file::{self, Remarks},
    kdbx::{Attachment, Confirmed, Cost, Limits, LockedFile, Settings, TransformedKey},
    key::CompositeKey,
    model::{Database, Time},
};

use keemesh_platform::{AppPaths, files::create_private_folder};

use crate::{
    credentials::Credentials,
    derivation::check,
    error::{Error, Result},
    keys::KeyRing,
    session::Unlocked,
    storage::{
        FileState, Latest, Step, StoredFile, Watch, Written, check_folder_of, create_beside,
        create_new, export, leftovers, no_watch,
    },
};

/// Everything that makes a file. A copy shares the memory with the original.
#[derive(Debug, Clone)]
pub(crate) struct Content {
    pub(crate) database: Arc<Database>,
    pub(crate) settings: Arc<Settings>,
    pub(crate) key: Arc<TransformedKey>,
    /// The master key from which `key` was derived.
    pub(crate) master_key: Arc<CompositeKey>,
}

impl Content {
    /// The bytes of the file. They are proven: opened again, they give the
    /// same database.
    pub(crate) fn to_file(&self) -> Result<Vec<u8>> {
        Ok(file::save(
            &self.database,
            &self.settings,
            &self.key,
            &Limits::DESKTOP,
        )?)
    }
}

/// Looks what the key derivation of a file will cost.
#[derive(Debug)]
pub struct CostJob {
    pub(crate) path: PathBuf,
}

impl CostJob {
    /// Runs the job. Returns the costs to which the user has to agree before
    /// the database can be opened, usually none (KDBX-07).
    ///
    /// # Errors
    ///
    /// [`Error::Read`] and the errors of the core if this is no database or
    /// one that this program cannot open.
    pub fn run(self) -> Result<Vec<Cost>> {
        let (data, _) = read(&self.path)?;
        let file = LockedFile::read(&data, &Limits::DESKTOP)?;
        match file.check(&Confirmed::nothing()) {
            Ok(()) => Ok(Vec::new()),
            Err(keemesh_core::Error::ConfirmationNeeded(costs)) => Ok(costs),
            Err(error) => Err(error.into()),
        }
    }
}

/// Opens a database.
#[derive(Debug)]
pub struct UnlockJob {
    pub(crate) path: PathBuf,
    pub(crate) credentials: Credentials,
    pub(crate) confirmed: Confirmed,
}

impl UnlockJob {
    /// Runs the job. [`crate::JobControl`] is a control that can be cancelled
    /// from another thread, during the key derivation and while the file is
    /// unpacked and read.
    ///
    /// Only one key is derived at a time. If another derivation is still
    /// running, also a cancelled one, this one waits for it.
    ///
    /// # Errors
    ///
    /// [`Error::Read`] and the errors of the core, above all
    /// [`keemesh_core::Error::WrongKey`] and
    /// [`keemesh_core::Error::ConfirmationNeeded`].
    pub fn run(self, control: &dyn Control) -> Result<Unlocked> {
        let keys = KeyRing::new(self.credentials.into_key(false)?);
        let (data, stored) = read(&self.path)?;
        // A file that was made for this purpose keeps the unpacking busy for
        // minutes, so the same control reaches there as well.
        let file = keys.open(&data, &self.confirmed, control)?;
        let opened = file.content;
        // The user may have cancelled at the very end.
        check(control)?;
        Ok(Unlocked {
            content: Content {
                database: Arc::new(opened.database),
                settings: Arc::new(opened.settings),
                key: file.key,
                master_key: file.master_key,
            },
            keys: Arc::new(keys),
            remarks: opened.remarks,
            file: Arc::new(Latest::new(stored)),
            leftovers: leftovers(&self.path),
            path: self.path,
        })
    }
}

fn read(path: &Path) -> Result<(Vec<u8>, StoredFile)> {
    StoredFile::read(path, Limits::DESKTOP.file_size).map_err(|error| Error::read(&error))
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
    /// Runs the job. A file that exists is never replaced, also if it appears
    /// while the job runs. The folder has to be there.
    ///
    /// # Errors
    ///
    /// [`Error::Write`] and the errors of the core. There is no new file then.
    pub fn run(self, control: &dyn Control) -> Result<Unlocked> {
        self.run_with(control, &no_watch)
    }

    /// Like [`CreateJob::run`], and creates the data folder of the program if
    /// the file is to lie right in it. It is missing until something is in it,
    /// and the user has not chosen it. Only the user can open it.
    ///
    /// Any other folder that is missing is a mistake in the path.
    ///
    /// # Errors
    ///
    /// Those of [`CreateJob::run`]. A new folder stays.
    pub fn run_in(self, paths: &AppPaths, control: &dyn Control) -> Result<Unlocked> {
        if self.path.parent() == Some(&paths.data) {
            create_private_folder(&paths.data).map_err(|error| Error::write(&error))?;
        }
        self.run(control)
    }

    pub(crate) fn run_with(self, control: &dyn Control, watch: Watch<'_>) -> Result<Unlocked> {
        let keys = KeyRing::new(self.credentials.into_key(true)?);
        // Known before the user waits for the key.
        if fs::symlink_metadata(&self.path).is_ok() {
            return Err(Error::Write(io::ErrorKind::AlreadyExists));
        }
        check_folder_of(&self.path).map_err(|error| Error::write(&error))?;
        let database = edit::new_database(&self.name, &self.name, Time::now())?;
        let mut settings = Settings::for_new_database()?;
        let key = keys.derive(control, |key| settings.renew_key(key, control))?;
        let content = Content {
            database: Arc::new(database),
            settings: Arc::new(settings),
            key,
            master_key: Arc::clone(keys.master_key()),
        };
        let data = content.to_file()?;
        create_new(&self.path, &data, watch).map_err(|error| Error::write(&error))?;
        Ok(Unlocked {
            content,
            keys: Arc::new(keys),
            remarks: Remarks::default(),
            file: Arc::new(Latest::new(StoredFile::created(&self.path, &data))),
            path: self.path,
            leftovers: Vec::new(),
        })
    }
}

/// Writes the state of a database into its file.
#[derive(Debug)]
pub struct SaveJob {
    pub(crate) content: Content,
    pub(crate) revision: u64,
    pub(crate) file: Arc<Latest<StoredFile>>,
    /// The name of the file as the session knows it.
    pub(crate) path: PathBuf,
}

/// What a [`SaveJob`] has done.
#[derive(Debug)]
pub struct Saved {
    pub(crate) revision: u64,
    pub(crate) report: SaveReport,
    pub(crate) file: Arc<Latest<StoredFile>>,
    /// The name of the file from now on.
    pub(crate) path: PathBuf,
}

/// What the user should know about a save.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SaveReport {
    /// The file has the changes.
    Done,
    /// Another program has changed the file in the meantime (DB-09). The
    /// changes were saved next to it, under this name.
    ///
    /// From now on this is the file of the session, so that the next change
    /// does not create a third one. [`crate::Session::original_path`] names
    /// the other one. The user has to be told both names, and
    /// [`crate::config::Config::register_beside`] puts the new one on the
    /// start page.
    SavedBeside(PathBuf),
    /// The file was gone and was written anew under its name. The user may
    /// have moved or deleted it on purpose.
    Recreated,
}

impl SaveJob {
    /// Runs the job. If it returns, the medium has the changes.
    ///
    /// # Errors
    ///
    /// * [`Error::Write`] and the errors of the core. The file is complete in
    ///   this case, and the session still has the changes. A new job can try
    ///   again.
    /// * [`Error::Discarded`] if the user has discarded the changes before the
    ///   file had them. The file is as before.
    pub fn run(self) -> Result<Saved> {
        self.run_with(&no_watch)
    }

    pub(crate) fn run_with(self, watch: Watch<'_>) -> Result<Saved> {
        let stopped = Cell::new(false);
        // The renaming is the last step before which nothing has happened to
        // the file. After it the changes are there, and the job ends as usual.
        let watch = |step| {
            if step != Step::FlushFolder && self.file.is_given_up() {
                stopped.set(true);
                return Err(io::ErrorKind::Interrupted.into());
            }
            watch(step)
        };
        let written = if self.file.has(self.revision) {
            None
        } else {
            if self.file.is_given_up() {
                return Err(Error::Discarded);
            }
            let data = self.content.to_file()?;
            let write = |file: &mut StoredFile| file.write(&data, &watch);
            let result = self.file.write(self.revision, write);
            result.map_err(|error| {
                if stopped.get() {
                    Error::Discarded
                } else {
                    Error::write(&error)
                }
            })?
        };
        // Compared with what the session knows and not taken from this write:
        // the file may have got its new name in an earlier job whose result
        // was lost with an error at the last step.
        let path = self.file.look(|file| file.path().to_owned());
        let report = if path != self.path {
            SaveReport::SavedBeside(path.clone())
        } else if written == Some(Written::Recreated) {
            SaveReport::Recreated
        } else {
            SaveReport::Done
        };
        Ok(Saved {
            revision: self.revision,
            report,
            file: self.file,
            path,
        })
    }
}

/// Writes the state of a database into another file.
#[derive(Debug)]
pub struct CopyJob {
    pub(crate) content: Content,
    pub(crate) path: PathBuf,
}

impl CopyJob {
    /// Runs the job. A file that exists is never replaced.
    ///
    /// # Errors
    ///
    /// [`Error::Write`], with [`io::ErrorKind::AlreadyExists`] if there is
    /// something with this name, and the errors of the core.
    pub fn run(self) -> Result<()> {
        let data = self.content.to_file()?;
        create_new(&self.path, &data, &no_watch).map_err(|error| Error::write(&error))
    }
}

/// Writes an attachment into a file of its own.
#[derive(Debug)]
pub struct ExportJob {
    /// The attachment.
    pub content: Attachment,
    /// The file. The user has agreed that it is replaced if it exists.
    pub path: PathBuf,
}

impl ExportJob {
    /// Runs the job. The new file is written beside the old one, forced to the
    /// medium and read back before it takes the name. After an error the old
    /// file is still there. Only the user can read a new file.
    ///
    /// # Errors
    ///
    /// [`Error::Write`], with [`io::ErrorKind::AlreadyExists`] if the name
    /// stands for a database, also over a link. That one is never replaced.
    pub fn run(self) -> Result<()> {
        let data = self.content.data().expose();
        export(&self.path, data, &no_watch).map_err(|error| Error::write(&error))
    }
}

/// Writes the state of a database into the data folder of the program.
#[derive(Debug)]
pub struct RescueJob {
    pub(crate) content: Content,
    pub(crate) revision: u64,
    pub(crate) file: Arc<Latest<StoredFile>>,
    pub(crate) original: PathBuf,
    pub(crate) folder: PathBuf,
}

/// A state of a database that was rescued.
#[derive(Debug)]
pub struct Rescued {
    pub(crate) revision: u64,
    pub(crate) file: Arc<Latest<StoredFile>>,
    path: PathBuf,
    time: SystemTime,
}

impl Rescued {
    /// The file. It is a database like every other one, with the master key of
    /// the original.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// When it was written.
    #[must_use]
    pub fn time(&self) -> SystemTime {
        self.time
    }
}

impl RescueJob {
    /// Runs the job. The new file is written like every other one, forced to
    /// the medium and read back. Only the user can read it, and it never
    /// replaces an earlier one.
    ///
    /// # Errors
    ///
    /// [`Error::Write`] and the errors of the core. The session still has the
    /// changes and must not be locked.
    pub fn run(self) -> Result<Rescued> {
        let data = self.content.to_file()?;
        let write = || {
            create_private_folder(&self.folder)?;
            let name = self.original.file_name().unwrap_or_default();
            create_beside(&self.folder.join(name), &data, &no_watch)
        };
        Ok(Rescued {
            path: write().map_err(|error| Error::write(&error))?,
            revision: self.revision,
            file: self.file,
            time: SystemTime::now(),
        })
    }
}

/// Looks whether a file is still the one that is open.
#[derive(Debug)]
pub struct LookJob {
    pub(crate) file: Arc<Latest<StoredFile>>,
}

impl LookJob {
    /// Runs the job. A save that is going on is waited for.
    ///
    /// # Errors
    ///
    /// [`Error::Read`] if the folder of the file is gone.
    pub fn run(self) -> Result<FileState> {
        let look = self.file.look(StoredFile::look);
        look.map_err(|error| Error::read(&error))
    }
}
