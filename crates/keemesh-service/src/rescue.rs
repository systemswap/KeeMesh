//! Changes that could not be saved in their own file while nobody was there
//! (SEC-03). They go into a copy in the data folder of the program.
//!
//! The configuration remembers the copy, see
//! [`Config::note_rescue`](crate::config::Config::note_rescue). Whatever keeps the
//! database from being written can keep the configuration from being written as well.
//! So a note is put beside the copy, before the copy itself: a small file that says
//! which content the copy has and from which database it comes. The next start finds
//! the copy with it.
//!
//! A copy is recognised by its whole content and never by its name. A file of
//! somebody else is not taken for one, and neither is a copy that has been changed
//! since: whoever did that knows of it. No copy is ever deleted here. What the user has
//! confirmed is marked in the note.

use std::{
    cell::OnceCell,
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

use keemesh_core::{kdbx::Limits, model::Uuid};
use keemesh_platform::{AppPaths, files::create_private_folder};
use keemesh_sync::fingerprint::Checksum;
use serde_json::Value;

use crate::{
    config::{Field, Object, RescueCopy},
    error::{Error, Result},
    jobs::Content,
    storage::{Latest, Step, StoredFile, Watch, create_beside, create_new, no_watch, replace_any},
};

/// The name of a note begins and ends like this. Between them are 16 random
/// characters.
const START: &str = "rescued-";
const END: &str = ".json";
const RANDOM: usize = 16;

/// A note has a path and a few numbers.
const MAX_NOTE: u64 = 1 << 16;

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
        self.run_with(&no_watch)
    }

    pub(crate) fn run_with(self, watch: Watch<'_>) -> Result<Rescued> {
        let data = self.content.to_file()?;
        let time = SystemTime::now();
        let note = Note {
            database: self.original.clone(),
            content: Checksum::of(&data),
            size: u64::try_from(data.len()).unwrap_or(u64::MAX),
            time,
            is_confirmed: false,
        };
        let noted = OnceCell::new();
        let write = || {
            create_private_folder(&self.folder)?;
            let name = self.original.file_name().unwrap_or_default();
            // The copy is complete then and only lacks its name. A medium that is full
            // has said so already.
            let write_note = |step| {
                watch(step)?;
                // Without a note the copy is still worth more than nothing, and the
                // configuration remembers it as well.
                if step == Step::Rename
                    && let Ok(path) = note.write_new(&self.folder)
                {
                    let _ = noted.set(path);
                }
                Ok(())
            };
            create_beside(&self.folder.join(name), &data, &write_note)
        };
        let path = write().map_err(|error| {
            // It is tried again and again, and each time would leave a note.
            if let Some(noted) = noted.get()
                && note.copy_in(&self.folder).is_none()
            {
                let _ = fs::remove_file(noted);
            }
            Error::write(&error)
        })?;
        Ok(Rescued {
            path,
            revision: self.revision,
            file: self.file,
            time,
        })
    }
}

/// A rescued copy that was found in the data folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundRescue {
    /// The file of the database whose changes are in the copy.
    pub database: PathBuf,
    /// The copy.
    pub copy: RescueCopy,
}

/// Looks for rescued copies that the user has not confirmed yet.
#[derive(Debug)]
pub struct FindRescuedJob {
    folder: PathBuf,
}

impl FindRescuedJob {
    /// For the data folder of the program.
    #[must_use]
    pub fn new(paths: &AppPaths) -> Self {
        Self {
            folder: paths.data.clone(),
        }
    }

    /// Runs the job. What cannot be read is left out, and nothing is changed.
    /// [`Config::note_found_rescue`](crate::config::Config::note_found_rescue) takes
    /// over what was found.
    #[must_use]
    pub fn run(self) -> Vec<FoundRescue> {
        let open = notes_in(&self.folder).filter(|(_, note)| !note.is_confirmed);
        let mut found = Vec::new();
        for (_, note) in open {
            if let Some(path) = note.copy_in(&self.folder) {
                found.push(FoundRescue {
                    database: note.database,
                    copy: RescueCopy {
                        path,
                        time: note.time,
                    },
                });
            }
        }
        found.sort_by_key(|found| found.copy.time);
        found
    }
}

/// Marks the note of a copy, so that the user is not told of it once more.
#[derive(Debug)]
pub struct ConfirmRescueJob {
    folder: PathBuf,
    copy: PathBuf,
}

impl ConfirmRescueJob {
    /// The user knows of this copy. It stays where it is.
    #[must_use]
    pub fn new(paths: &AppPaths, copy: PathBuf) -> Self {
        Self {
            folder: paths.data.clone(),
            copy,
        }
    }

    /// Runs the job. Without success the user is told once more at the next start.
    pub fn run(self) {
        for (path, mut note) in notes_in(&self.folder) {
            if !note.is_confirmed && note.is_of(&self.copy) {
                note.is_confirmed = true;
                let _ = replace_any(&path, &note.to_bytes(), &no_watch);
            }
        }
    }
}

/// What lies beside a rescued copy.
#[derive(Debug, PartialEq, Eq)]
struct Note {
    database: PathBuf,
    content: Checksum,
    size: u64,
    time: SystemTime,
    is_confirmed: bool,
}

/// The notes in a folder. Whatever is none of ours is left out.
fn notes_in(folder: &Path) -> impl Iterator<Item = (PathBuf, Note)> + use<> {
    let files = files_in(folder, is_note);
    files.filter_map(|path| {
        let (data, _) = StoredFile::read(&path, MAX_NOTE).ok()?;
        // Of a longer file, this is only the beginning.
        let is_short = u64::try_from(data.len()).is_ok_and(|length| length <= MAX_NOTE);
        Some((path, Note::from_bytes(&data).filter(|_| is_short)?))
    })
}

/// The files in a folder whose name is a wanted one. A link is none.
fn files_in(folder: &Path, is_wanted: fn(&OsStr) -> bool) -> impl Iterator<Item = PathBuf> + use<> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .filter(move |entry| {
            is_wanted(&entry.file_name()) && entry.file_type().is_ok_and(|kind| kind.is_file())
        })
        .map(|entry| entry.path())
}

fn is_note(name: &OsStr) -> bool {
    let name = name.to_str().and_then(|name| name.strip_prefix(START));
    let random = name.and_then(|name| name.strip_suffix(END));
    random.is_some_and(|random| {
        random.len() == RANDOM && random.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}

fn is_database_name(name: &OsStr) -> bool {
    let extension = Path::new(name).extension();
    extension.is_some_and(|extension| extension.eq_ignore_ascii_case("kdbx"))
}

impl Note {
    /// Writes the note into a new file and returns its name.
    fn write_new(&self, folder: &Path) -> io::Result<PathBuf> {
        let random = Uuid::new_random().map_err(|_| io::ErrorKind::Other)?;
        let random = format!("{random:?}");
        let random = random.get(..RANDOM).unwrap_or(&random);
        let path = folder.join(format!("{START}{random}{END}"));
        create_new(&path, &self.to_bytes(), &no_watch)?;
        Ok(path)
    }

    fn to_bytes(&self) -> Vec<u8> {
        let object = Object::from_iter([
            ("schema".to_owned(), 1.into()),
            ("database".to_owned(), self.database.write()),
            ("sha256".to_owned(), self.content.write()),
            ("size".to_owned(), self.size.into()),
            ("time".to_owned(), self.time.write()),
            ("confirmed".to_owned(), self.is_confirmed.into()),
        ]);
        Value::Object(object).to_string().into_bytes()
    }

    fn from_bytes(data: &[u8]) -> Option<Self> {
        let value: Value = serde_json::from_slice(data).ok()?;
        let object = value.as_object()?;
        Some(Self {
            database: PathBuf::read(object.get("database")?)?,
            content: Checksum::read(object.get("sha256")?)?,
            size: object.get("size")?.as_u64()?,
            time: SystemTime::read(object.get("time")?)?,
            // If that cannot be read, the user is rather told once more.
            is_confirmed: object.get("confirmed").and_then(Value::as_bool) == Some(true),
        })
    }

    /// The copy to which the note belongs, if it is there and unchanged.
    fn copy_in(&self, folder: &Path) -> Option<PathBuf> {
        files_in(folder, is_database_name).find(|path| self.is_of(path))
    }

    fn is_of(&self, copy: &Path) -> bool {
        // Most files have another size and need not be read.
        let size = fs::metadata(copy).map(|found| found.len());
        size.is_ok_and(|size| size == self.size)
            && StoredFile::read(copy, Limits::DESKTOP.file_size)
                .is_ok_and(|(_, file)| file.content() == self.content)
    }
}

#[cfg(test)]
mod tests;
