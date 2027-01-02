//! Reading and writing the file of the configuration.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use keemesh_platform::{
    AppPaths,
    files::{LockFile, create_private_folder, is_in_use},
};

use super::{
    Config,
    document::{self, Object, SCHEMA, as_written_here},
    merge::merge,
};
use crate::{
    error::{Error, Result},
    storage::{Latest, StoredFile, Watch, make_permanent, move_aside, no_watch, replace_any},
};

/// The name of the file.
const FILE: &str = "config.json";

/// The name of the last valid version before the present one.
const BACKUP: &str = "config.json.bak";

/// The file whose lock belongs to the program that is just writing.
const LOCK: &str = "config.lock";

/// Much longer than a program needs to write two small files.
const PATIENCE: Duration = Duration::from_secs(10);

/// A file above this size is not a configuration of this program.
const MAX_SIZE: u64 = 16 << 20;

/// The end of the name of a database.
const DATABASE: &str = "kdbx";

/// Reads the configuration once and writes it whenever it has changed.
///
/// What another program has written meanwhile stays in the file, as far as this one has not
/// changed the same. It is in use here from the next start on.
#[derive(Debug)]
pub struct ConfigStore {
    file: Arc<Latest<ConfigFile>>,
    /// The document as it was read or written last, with everything that this
    /// version of the program does not know.
    document: Object,
    /// Counts the jobs.
    number: u64,
}

/// What the user should know about the configuration at the start.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConfigNotice {
    /// Nothing. This is also the case at the very first start.
    Fine,
    /// The configuration was damaged or missing, and its last version before
    /// that is in use. The latest changes to the settings may be missing.
    BackupUsed {
        /// The damaged file, if there was one.
        kept: Option<PathBuf>,
    },
    /// The configuration was damaged, and there is no older version. The
    /// program starts as if it were new. The databases are untouched, and
    /// [`databases_in_data_folder`] finds some of them.
    Lost {
        /// The damaged file.
        kept: PathBuf,
    },
    /// The configuration comes from a newer version of the program. It is
    /// used as far as this version understands it, and never written.
    Newer,
    /// There is a configuration, but the system does not let it be read. The
    /// program starts as if it were new and never writes over it.
    Unreadable(io::ErrorKind),
}

/// The files of the configuration.
#[derive(Debug)]
struct ConfigFile {
    folder: PathBuf,
    /// The document as this program has read or written it last. In the file there can be
    /// more.
    known: Object,
    /// Why nothing must be written.
    refusal: Option<Error>,
    /// How long another program is waited for that is just writing.
    patience: Duration,
}

/// What a file contains.
enum Found {
    Valid(Object),
    Newer(Object),
    Missing,
    Damaged,
    Unreadable(io::ErrorKind),
}

impl ConfigStore {
    /// Reads the configuration. The program starts whatever is found (CFG-04).
    ///
    /// After every notice except [`ConfigNotice::Fine`], a first
    /// [`ConfigStore::save_job`] makes the state permanent.
    #[must_use]
    pub fn open(paths: &AppPaths) -> (Self, Config, ConfigNotice) {
        let folder = paths.config.clone();
        let (document, notice) = load(&folder);
        let document = as_written_here(document);
        let refusal = match notice {
            ConfigNotice::Newer => Some(Error::NewerConfig),
            ConfigNotice::Unreadable(kind) => Some(Error::Write(kind)),
            _ => None,
        };
        let config = document::read(&document);
        let store = Self {
            file: Arc::new(Latest::new(ConfigFile {
                folder,
                known: document.clone(),
                refusal,
                patience: PATIENCE,
            })),
            document,
            number: 0,
        };
        (store, config, notice)
    }

    /// A store that gives up at once when another program is just writing.
    #[cfg(test)]
    pub(super) fn without_patience(self) -> Self {
        self.file.settle(|file, _| file.patience = Duration::ZERO);
        self
    }

    /// Writes the configuration. The jobs may run at the same time and end in
    /// any order: an older state never replaces a newer one.
    pub fn save_job(&mut self, config: &Config) -> ConfigJob {
        document::write(&mut self.document, config);
        self.number += 1;
        ConfigJob {
            file: Arc::clone(&self.file),
            number: self.number,
            document: self.document.clone(),
        }
    }
}

/// Writes one state of the configuration.
#[derive(Debug)]
pub struct ConfigJob {
    file: Arc<Latest<ConfigFile>>,
    number: u64,
    document: Object,
}

impl ConfigJob {
    /// Runs the job.
    ///
    /// # Errors
    ///
    /// * [`Error::NewerConfig`] if the file comes from a newer version of the
    ///   program,
    /// * [`Error::Write`] with the reason why it cannot be written, also that another
    ///   program does not stop writing. The old configuration is still there in both
    ///   cases.
    pub fn run(self) -> Result<()> {
        self.run_with(&no_watch)
    }

    pub(crate) fn run_with(self, watch: Watch<'_>) -> Result<()> {
        let write = |file: &mut ConfigFile| file.write(self.document, watch);
        self.file.write(self.number, write).map(|_| ())
    }
}

impl ConfigFile {
    /// Writes the backup and then the file. One of them is valid at any time.
    fn write(&mut self, document: Object, watch: Watch<'_>) -> Result<()> {
        if let Some(refusal) = &self.refusal {
            return Err(refusal.clone());
        }
        let error = |error: io::Error| Error::write(&error);
        create_private_folder(&self.folder).map_err(error)?;
        // Without it, a change that another program makes in this moment would be lost. Where
        // there can be no lock, this is no reason to lose the own one.
        let lock = match LockFile::wait_for(&self.folder.join(LOCK), self.patience) {
            Err(cause) if is_in_use(&cause) => return Err(error(cause)),
            lock => lock.ok(),
        };
        let path = self.folder.join(FILE);
        // Looked at again: another program or the user may have been there.
        let data = match read(&path) {
            Ok(present) => match judge(&present) {
                Found::Valid(found) => {
                    let data = self.with_other_changes(&document, found);
                    if present == data {
                        make_permanent(&path, watch).map_err(error)?;
                        self.known = document;
                        return Ok(());
                    }
                    let backup = self.folder.join(BACKUP);
                    replace_any(&backup, &present, watch).map_err(error)?;
                    data
                }
                Found::Newer(_) => return Err(Error::NewerConfig),
                _ => {
                    move_aside(&path).map_err(error)?;
                    text_of(&document)
                }
            },
            Err(cause) if cause.kind() == io::ErrorKind::NotFound => text_of(&document),
            Err(cause) => return Err(error(cause)),
        };
        let result = replace_any(&path, &data, watch);
        // The last step can fail when the file is there already.
        if result.is_ok() || read(&path).is_ok_and(|present| present == data) {
            self.known = document;
        }
        drop(lock);
        result.map_err(error)
    }

    /// What has to be in the file, in which `found` is now.
    fn with_other_changes(&self, document: &Object, found: Object) -> Vec<u8> {
        let found = as_written_here(found);
        if found == self.known {
            return text_of(document);
        }
        text_of(&merge(&self.known, document, &found))
    }
}

/// The document as it is in the file.
fn text_of(document: &Object) -> Vec<u8> {
    let mut text = format!("{:#}", serde_json::Value::Object(document.clone()));
    text.push('\n');
    text.into_bytes()
}

/// Finds the document to start with.
fn load(folder: &Path) -> (Object, ConfigNotice) {
    let path = folder.join(FILE);
    let is_damaged = match look(&path) {
        Found::Valid(document) => return (document, ConfigNotice::Fine),
        Found::Newer(document) => return (document, ConfigNotice::Newer),
        Found::Unreadable(kind) => return unreadable(kind),
        Found::Missing => false,
        Found::Damaged => true,
    };
    let backup = folder.join(BACKUP);
    let found = look(&backup);
    // Nothing is moved as long as nobody knows what the backup contains.
    if let Found::Unreadable(kind) = found {
        return unreadable(kind);
    }
    // If the file cannot be moved, it stays where it is.
    let keep = |path: PathBuf| move_aside(&path).unwrap_or(path);
    let kept = is_damaged.then(|| keep(path));
    match found {
        Found::Valid(document) => (document, ConfigNotice::BackupUsed { kept }),
        Found::Newer(document) => (document, ConfigNotice::Newer),
        Found::Damaged => {
            let backup = keep(backup);
            let kept = kept.unwrap_or(backup);
            (Object::new(), ConfigNotice::Lost { kept })
        }
        Found::Missing | Found::Unreadable(_) => {
            let notice = kept.map_or(ConfigNotice::Fine, |kept| ConfigNotice::Lost { kept });
            (Object::new(), notice)
        }
    }
}

fn unreadable(kind: io::ErrorKind) -> (Object, ConfigNotice) {
    (Object::new(), ConfigNotice::Unreadable(kind))
}

fn look(path: &Path) -> Found {
    match read(path) {
        Ok(data) => judge(&data),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Found::Missing,
        Err(error) => Found::Unreadable(error.kind()),
    }
}

fn read(path: &Path) -> io::Result<Vec<u8>> {
    StoredFile::read(path, MAX_SIZE).map(|(data, _)| data)
}

fn judge(data: &[u8]) -> Found {
    if data.len() as u64 > MAX_SIZE {
        return Found::Damaged;
    }
    let Ok(document) = serde_json::from_slice::<Object>(data) else {
        return Found::Damaged;
    };
    match document::schema(&document) {
        None => Found::Damaged,
        Some(schema) if schema > SCHEMA => Found::Newer(document),
        Some(_) => Found::Valid(document),
    }
}

/// The databases in the data folder of the program, in the order of their
/// names. They are offered to the user after [`ConfigNotice::Lost`] (CFG-04).
#[must_use]
pub fn databases_in_data_folder(paths: &AppPaths) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(&paths.data) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    found.retain(|path| {
        let is_database = path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case(DATABASE));
        is_database && path.is_file()
    });
    found.sort();
    found
}
