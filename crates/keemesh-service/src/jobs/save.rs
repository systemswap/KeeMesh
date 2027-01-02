//! From the memory to the file, and from there what another program has written.

use std::{cell::Cell, io, path::PathBuf, sync::Arc};

use keemesh_core::kdbx::Confirmed;

use super::Content;
use crate::{
    error::{Error, Result},
    foreign::{Foreign, Look, look},
    keys::KeyRing,
    storage::{Latest, Step, StoredFile, Watch, Written, no_watch},
};

/// How often a save begins again in the same job because the file has changed back
/// to the known one.
const ROUNDS: u32 = 5;

/// A state of a database and its file, and what opens a file that another program
/// has written in its place.
#[derive(Debug)]
pub(crate) struct Work {
    pub(crate) content: Content,
    pub(crate) revision: u64,
    pub(crate) file: Arc<Latest<StoredFile>>,
    /// The name of the file as the session knows it.
    pub(crate) path: PathBuf,
    pub(crate) keys: Arc<KeyRing>,
    /// The costs to which the user has agreed for the file.
    pub(crate) confirmed: Confirmed,
}

impl Work {
    fn look(&self, watch: Watch<'_>) -> Result<Look> {
        look(
            &self.file,
            &self.content,
            &self.keys,
            &self.confirmed,
            watch,
        )
    }

    /// A result without a report.
    fn done(self, foreign: Option<Box<Foreign>>) -> Saved {
        Saved {
            revision: self.revision,
            report: SaveReport::Done,
            path: self.file.look(|file| file.path().to_owned()),
            file: self.file,
            foreign,
            is_save: true,
        }
    }
}

/// Writes the state of a database into its file.
#[derive(Debug)]
pub struct SaveJob {
    pub(crate) work: Work,
    /// Whether the changes of another program are merged. Otherwise the file is
    /// saved beside the other one.
    pub(crate) may_merge: bool,
}

/// What a [`SaveJob`] or a [`TakeInJob`] has done.
#[derive(Debug)]
pub struct Saved {
    pub(crate) revision: u64,
    pub(crate) report: SaveReport,
    pub(crate) file: Arc<Latest<StoredFile>>,
    /// The name of the file from now on.
    pub(crate) path: PathBuf,
    /// What another program has written. Nothing was saved then, and the report is
    /// that of [`crate::Session::saved`]: whether there is news depends on the state
    /// that the session has by then.
    pub(crate) foreign: Option<Box<Foreign>>,
    /// Whether a save was wanted, and not only a look.
    pub(crate) is_save: bool,
}

/// What the user should know about a save.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SaveReport {
    /// The file has the changes.
    Done,
    /// Another program has changed the file in the meantime, and what it has
    /// written is part of the database now (DB-09).
    ///
    /// Usually the file does not have the changes of the user yet, and
    /// [`crate::Session::is_saved`] says so: whoever has started the save starts
    /// another one. After a few in a row that have only found another new file, the
    /// next one ends with [`SaveReport::SavedBeside`], so that this comes to an end.
    Merged {
        /// Whether the database has something that it did not have before. Then the
        /// user has to be told, and everything that is shown has to be shown anew.
        has_news: bool,
    },
    /// Another program has changed the file in the meantime, and both cannot be
    /// merged: the file cannot be read, it has another key, or it is another
    /// database (DB-09). The changes were saved next to it, under this name.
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

/// How a [`SaveJob`] has ended.
enum Outcome {
    /// The file has the state, or a newer one.
    Written(Option<Written>),
    Foreign(Box<Foreign>),
}

impl SaveJob {
    /// Runs the job. If it returns, the medium has the changes, or it has those of
    /// another program and nothing was written. [`crate::Session::saved`] says
    /// which.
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
        let written = if self.work.file.has(self.work.revision) {
            None
        } else {
            match self.write(watch)? {
                Outcome::Written(written) => written,
                Outcome::Foreign(foreign) => return Ok(self.work.done(Some(foreign))),
            }
        };
        let is_known_as = self.work.path.clone();
        let mut saved = self.work.done(None);
        // Compared with what the session knows and not taken from this write:
        // the file may have got its new name in an earlier job whose result
        // was lost with an error at the last step.
        if saved.path != is_known_as {
            saved.report = SaveReport::SavedBeside(saved.path.clone());
        } else if written == Some(Written::Recreated) {
            saved.report = SaveReport::Recreated;
        }
        Ok(saved)
    }

    fn write(&self, watch: Watch<'_>) -> Result<Outcome> {
        let Work {
            content,
            revision,
            file,
            ..
        } = &self.work;
        let stopped = Cell::new(false);
        // The renaming is the last step before which nothing has happened to
        // the file. After it the changes are there, and the job ends as usual.
        let watch = |step| {
            if step != Step::FlushFolder && file.is_given_up() {
                stopped.set(true);
                return Err(io::ErrorKind::Interrupted.into());
            }
            watch(step)
        };
        let failed = |error: Error| match error {
            _ if stopped.get() => Error::Discarded,
            // For the user it is the save that has failed.
            Error::Read(kind) => Error::Write(kind),
            error => error,
        };
        if file.is_given_up() {
            return Err(Error::Discarded);
        }
        let data = content.to_file()?;
        let rounds = if self.may_merge { ROUNDS } else { 0 };
        for _ in 0..rounds {
            // `None` is a file of another program.
            let write = |file: &mut StoredFile| match file.write_if_known(&data, &watch) {
                Ok(written) => written.ok_or(None),
                Err(error) => Err(Some(error)),
            };
            match file.write(*revision, write) {
                Ok(written) => return Ok(Outcome::Written(written)),
                Err(Some(error)) => return Err(failed(Error::write(&error))),
                Err(None) => {}
            }
            match self.work.look(&watch).map_err(failed)? {
                Look::Foreign(foreign) => return Ok(Outcome::Foreign(foreign)),
                Look::Nothing => {}
                Look::Unusable => break,
            }
        }
        let written = file.write(*revision, |file| file.write(&data, &watch));
        written
            .map(Outcome::Written)
            .map_err(|error| failed(Error::write(&error)))
    }
}

/// Takes the changes of another program into the database, although there is nothing
/// to save (DB-09). For the moment in which the user comes back to the window.
#[derive(Debug)]
pub struct TakeInJob {
    pub(crate) work: Work,
}

impl TakeInJob {
    /// Runs the job. It writes nothing. The result is for
    /// [`crate::Session::saved`], and `None` if the file is the known one or gone.
    ///
    /// # Errors
    ///
    /// * [`Error::Changed`] if there is another file with which the database cannot
    ///   be merged. The next save puts the changes of the user beside it.
    /// * [`Error::Discarded`] if the user has discarded the changes,
    /// * [`Error::Read`] and [`keemesh_core::Error::OutOfMemory`] if it is not known
    ///   what is there. The next look can find out.
    pub fn run(self) -> Result<Option<Saved>> {
        match self.work.look(&no_watch)? {
            Look::Foreign(foreign) => Ok(Some(Saved {
                is_save: false,
                ..self.work.done(Some(foreign))
            })),
            Look::Nothing => Ok(None),
            Look::Unusable => Err(Error::Changed),
        }
    }
}
