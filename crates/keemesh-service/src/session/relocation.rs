//! The part of a session in moving its file, see [`crate::relocation`].

use std::{path::PathBuf, sync::Arc};

use super::Session;
use crate::{
    config::Config,
    error::{Error, Result},
    relocation::{Former, RelocateJob, Relocated},
    storage::StoredFile,
};

impl Session {
    /// Copies the file to another place, to go on there. `None` as long as a sync
    /// is running, because it still works with the present file.
    ///
    /// Nobody may save or sync the database until [`Session::relocated`] has got
    /// the result.
    ///
    /// # Errors
    ///
    /// [`Error::Locked`], also for a hidden database, and [`Error::NotSaved`] if
    /// there are changes that the file does not have.
    pub fn relocate_job(&self, to: PathBuf, config: &Config) -> Result<Option<RelocateJob>> {
        let open = self.visible().ok_or(Error::Locked)?;
        if !self.is_saved() {
            return Err(Error::NotSaved);
        }
        Ok((!self.is_syncing()).then(|| RelocateJob {
            from: self.path.clone(),
            to,
            database: Arc::clone(&open.content.database),
            keys: Arc::clone(&open.keys),
            file: Arc::clone(&open.file),
            targets: config.local_targets(),
        }))
    }

    /// Goes on with the copy. The database stays open, and what was changed in the
    /// meantime is saved there.
    ///
    /// The former file is as it was. It has to stay until the configuration with
    /// the new place is written, see [`Config::relocated`]: until then the next
    /// start of the program opens it. If that fails, [`Session::back_to`] is the
    /// way back.
    ///
    /// # Errors
    ///
    /// The copy, if it is of no use: the database was locked or hidden in the
    /// meantime, or its file has got another content. [`Relocated::undo`] deletes
    /// it.
    pub fn relocated(&mut self, done: Relocated) -> Result<Former, Box<Relocated>> {
        let is_syncing = self.is_syncing();
        let Some(open) = self.open.as_mut().filter(|_| !self.is_hidden) else {
            return Err(Box::new(done));
        };
        let is_present = Arc::ptr_eq(&open.file, &done.former.file)
            && open.file.look(StoredFile::content) == done.former.content;
        if is_syncing || !is_present {
            return Err(Box::new(done));
        }
        let Relocated { file, path, former } = done;
        open.file = file;
        open.path.clone_from(&path);
        self.journal = Some(open.file.look(|file| file.journal().clone()));
        self.path = path;
        Ok(former)
    }

    /// Goes back to the former file, because the configuration with the new place
    /// could not be written, see [`Config::back_to`]. The database can be open or
    /// locked.
    ///
    /// Returns `false` and changes nothing if the database was saved at the new
    /// place already. The former file is an older state then.
    pub fn back_to(&mut self, former: &Former) -> bool {
        let content = self.journal.as_ref().map(super::Journal::present);
        let may_convert = self
            .journal
            .as_ref()
            .is_some_and(super::Journal::may_convert);
        let is_working = self.open.is_some() && self.is_syncing();
        if self.path != former.new_path || content != Some(former.content) || is_working {
            return false;
        }
        // Of a locked database only what has not arrived is being sent. The next
        // sync finds out what has become of it.
        self.end_sync();
        if let Some(open) = &mut self.open {
            open.file = Arc::clone(&former.file);
            open.path.clone_from(&former.path);
        }
        let journal = former.file.look(|file| file.journal().clone());
        // The user may have agreed since the copy was made.
        if may_convert {
            journal.allow_conversion();
        }
        self.journal = Some(journal);
        self.path.clone_from(&former.path);
        true
    }
}
