//! One database that is open or locked (ARC-06a).

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use keemesh_core::{
    file::Remarks,
    kdbx::Confirmed,
    model::{Database, Time},
};
use keemesh_platform::AppPaths;
use keemesh_sync::fingerprint::Sent;

use crate::{
    JobControl,
    credentials::Credentials,
    error::{Error, Result},
    jobs::{
        Content, CopyJob, CostJob, LookJob, SaveJob, SaveReport, Saved, TakeInJob, UnlockJob, Work,
    },
    keys::KeyRing,
    removal::{DeleteJob, RemovableFile, RemovalJob, TrashJob, WithoutTrash},
    rescue::{RescueJob, Rescued},
    reveal::{Pass, RevealJob, Revealed},
    storage::{Journal, Latest, Leftover, StoredFile},
    sync::TargetId,
};

/// How often in a row a save may find another new file of another program. The next
/// one writes its own file beside it, so that locking and closing come to an end.
const MERGES: u32 = 5;

/// A database that is on the start page or in a tab.
#[derive(Debug)]
pub struct Session {
    path: PathBuf,
    /// See [`Session::original_path`].
    original: Option<PathBuf>,
    open: Option<Unlocked>,
    /// See [`Session::hide`]. Only with changes that are not saved.
    is_hidden: bool,
    /// Counts how often the database was hidden, so that a proof for an
    /// earlier time does not show it.
    hidings: u64,
    /// Counts the changes since the database was opened. The file has the
    /// state with the number `saved`.
    revision: u64,
    saved: u64,
    /// How often in a row a save has only found what another program has written.
    merges: u32,
    /// The sync that is running. Every visit and every result of another one is
    /// dropped.
    sync: Option<Arc<JobControl>>,
    /// What the working copy has replaced since it was opened. It stays after
    /// locking, because the configuration is written after the file.
    journal: Option<Journal>,
    /// What the user has said about a file of version 3.
    consent: Consent,
    /// The state that a rescued copy has, see [`Session::note_rescued`].
    rescued: Option<u64>,
    /// What is being sent and not in the configuration yet.
    sending: Vec<(TargetId, Sent)>,
}

/// Who can see a database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    /// Nobody: the key and the content are not in memory.
    Locked,
    /// Everybody at the computer.
    Open,
    /// Nobody, but the key and the content are still in memory, because there
    /// are changes that could not be saved. See [`Session::hide`].
    Hidden,
}

/// The content of an open database with everything that is needed to save it.
#[derive(Debug)]
pub struct Unlocked {
    pub(crate) content: Content,
    /// Open the files from sync targets, and the own one after another program
    /// has saved it.
    pub(crate) keys: Arc<KeyRing>,
    /// The costs of the key derivation to which the user has agreed.
    pub(crate) confirmed: Confirmed,
    pub(crate) remarks: Remarks,
    /// The file. Every job for it holds the same one, so that no two of them
    /// write at the same time.
    pub(crate) file: Arc<Latest<StoredFile>>,
    /// The name of the file when it was opened.
    pub(crate) path: PathBuf,
    pub(crate) leftovers: Vec<Leftover>,
}

impl Session {
    /// A locked database.
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            original: None,
            open: None,
            is_hidden: false,
            hidings: 0,
            revision: 0,
            saved: 0,
            merges: 0,
            sync: None,
            journal: None,
            consent: Consent::default(),
            rescued: None,
            sending: Vec::new(),
        }
    }

    /// The file. It becomes another one with [`SaveReport::SavedBeside`].
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The file from which the database came, if another program has changed
    /// it and the changes of the user are in [`Session::path`] instead.
    ///
    /// Both files are different states of the same database then, and the user
    /// has to know it: the start page still leads to this one. It stays after
    /// locking, so that the unlock page can show it as well.
    #[must_use]
    pub fn original_path(&self) -> Option<&Path> {
        self.original.as_deref()
    }

    /// Whether the database can be seen.
    #[must_use]
    pub fn state(&self) -> SessionState {
        match self.open {
            None => SessionState::Locked,
            Some(_) if self.is_hidden => SessionState::Hidden,
            Some(_) => SessionState::Open,
        }
    }

    /// The open database for everything that shows or changes it. A hidden one
    /// is like a locked one there, and only the jobs that save it ask for
    /// `open` directly.
    fn visible(&self) -> Option<&Unlocked> {
        self.open.as_ref().filter(|_| !self.is_hidden)
    }

    /// The content, or `None` if the database is locked or hidden.
    #[must_use]
    pub fn database(&self) -> Option<&Database> {
        self.visible().map(|open| &*open.content.database)
    }

    /// What the user should know about the file, if it is open.
    #[must_use]
    pub fn remarks(&self) -> Option<&Remarks> {
        self.visible().map(|open| &open.remarks)
    }

    /// Files that an interrupted save has left beside the database, if it is
    /// open. They can hold changes that the database does not have.
    #[must_use]
    pub fn leftovers(&self) -> &[Leftover] {
        self.visible().map_or(&[], |open| &open.leftovers)
    }

    /// Looks what the key derivation of the file will cost, before the user
    /// enters the master password.
    #[must_use]
    pub fn cost_job(&self) -> CostJob {
        CostJob {
            path: self.path.clone(),
        }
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

    /// Takes over the result of [`UnlockJob::run`] or
    /// [`crate::CreateJob::run`]. A file of version 3 can only be looked at then,
    /// until [`Session::allow_conversion`].
    ///
    /// Returns `false` if the database is open already and has changes that
    /// are not saved. It stays as it is then, and the result is dropped. A
    /// hidden database is always such a one: [`Session::reveal_job`] shows it.
    pub fn unlocked(&mut self, content: Unlocked) -> bool {
        if !self.is_saved() {
            return false;
        }
        self.end_sync();
        self.path.clone_from(&content.path);
        self.journal = Some(content.file.look(|file| file.journal().clone()));
        self.open = Some(content);
        self.revision = 0;
        self.saved = 0;
        self.merges = 0;
        self.consent = Consent::default();
        self.rescued = None;
        true
    }

    /// Changes the database. If the change fails, the database is as before.
    /// [`crate::next_step`] says what follows, usually a
    /// [`Session::save_job`] (DB-08).
    ///
    /// The change works on a copy, which shares all texts and attachments with
    /// the original. If there is no memory for it, that is an error and not the
    /// end of the program (KDBX-07). For ten thousand entries with three earlier versions each,
    /// this takes less than 50 milliseconds.
    ///
    /// # Errors
    ///
    /// [`Error::Locked`], [`Error::ReadOnly`], or the error of the change.
    pub fn change<T>(
        &mut self,
        change: impl FnOnce(&mut Database, Time) -> keemesh_core::Result<T>,
    ) -> Result<T> {
        if self.is_read_only() {
            return Err(Error::ReadOnly);
        }
        if self.is_hidden {
            return Err(Error::Locked);
        }
        let content = &mut self.open.as_mut().ok_or(Error::Locked)?.content;
        let mut changed = content.database.copy()?;
        let result = change(&mut changed, Time::now())?;
        if changed != *content.database {
            content.database = Arc::new(changed);
            self.revision += 1;
        }
        Ok(result)
    }

    /// Whether the file has every change.
    #[must_use]
    pub fn is_saved(&self) -> bool {
        self.revision == self.saved
    }

    /// Saves the present state, or `None` if there is nothing to save. A hidden
    /// database can be saved like an open one.
    ///
    /// Several jobs may run at the same time and end in any order: an older
    /// state never replaces a newer one.
    ///
    /// If another program has changed the file, the job only brings back what it has
    /// written (DB-09). [`Session::saved`] merges it, and there is something to save
    /// afterwards, unless the other program had it all.
    ///
    /// As long as the user [has to agree to a conversion](Session::conversion), the job
    /// ends with [`Error::OldFormat`].
    ///
    /// # Errors
    ///
    /// [`Error::Locked`].
    pub fn save_job(&self) -> Result<Option<SaveJob>> {
        let open = self.open.as_ref().ok_or(Error::Locked)?;
        if self.is_saved() {
            return Ok(None);
        }
        Ok(Some(SaveJob {
            work: self.work(open),
            may_merge: self.merges < MERGES,
        }))
    }

    fn work(&self, open: &Unlocked) -> Work {
        Work {
            content: open.content.clone(),
            revision: self.revision,
            file: Arc::clone(&open.file),
            path: self.path.clone(),
            keys: Arc::clone(&open.keys),
            confirmed: open.confirmed.clone(),
        }
    }

    /// Takes over the result of [`SaveJob::run`] or [`TakeInJob::run`]. Changes that
    /// were made in the meantime still have to be saved, see [`Session::is_saved`],
    /// and so has what was merged. If the file has everything, a hidden database is
    /// locked now: nothing keeps it in memory any longer.
    pub fn saved(&mut self, result: Saved) -> SaveReport {
        let is_own = self.is_own(&result.file);
        if let Some(foreign) = result.foreign {
            self.merges += u32::from(is_own && result.is_save);
            let has_news = is_own && self.take_in(*foreign, result.revision);
            return SaveReport::Merged { has_news };
        }
        // The result of another session or of an earlier opening says nothing
        // about these changes.
        if is_own {
            self.merges = 0;
            // An older job that ends later may not know the present name.
            let is_newest = result.revision >= self.saved;
            self.saved = self.saved.max(result.revision);
            if is_newest && self.path != result.path {
                self.original = Some(std::mem::replace(&mut self.path, result.path));
            }
            if self.is_hidden && self.is_saved() {
                self.close();
            }
        }
        result.report
    }

    /// Saves the present state in another file and leaves everything else as
    /// it is: the session still belongs to its own file, and a change that is
    /// not saved there stays unsaved.
    ///
    /// This is possible for a hidden database as well, and the way out if its
    /// own medium is full or cannot be written. The copy shows nothing: it has
    /// the same key. The database stays hidden.
    ///
    /// # Errors
    ///
    /// [`Error::Locked`].
    pub fn copy_job(&self, path: PathBuf) -> Result<CopyJob> {
        let open = self.open.as_ref().ok_or(Error::Locked)?;
        Ok(CopyJob {
            content: open.content.clone(),
            path,
        })
    }

    /// Saves the present state in the data folder of the program, if it cannot
    /// be saved in its own file and nobody is there to decide, see
    /// [`crate::after_failed_save`].
    ///
    /// # Errors
    ///
    /// [`Error::Locked`].
    pub fn rescue_job(&self, paths: &AppPaths) -> Result<RescueJob> {
        let open = self.open.as_ref().ok_or(Error::Locked)?;
        Ok(RescueJob {
            content: open.content.clone(),
            revision: self.revision,
            file: Arc::clone(&open.file),
            original: self.path.clone(),
            folder: paths.data.clone(),
        })
    }

    /// Locks after the changes were rescued. The user finds them in the file
    /// that [`Rescued::path`] names; [`crate::config::Config::note_rescue`]
    /// remembers it for the next unlocking. If the configuration cannot be written,
    /// [`crate::FindRescuedJob`] finds the file at the next start.
    ///
    /// # Errors
    ///
    /// [`Error::NotSaved`] if there are changes that the rescued file does not
    /// have. The database stays open or hidden then.
    pub fn lock_rescued(&mut self, rescued: &Rescued) -> Result<()> {
        if self.open.is_none() {
            return Ok(());
        }
        if !self.is_own(&rescued.file) || rescued.revision != self.revision {
            return Err(Error::NotSaved);
        }
        self.discard();
        Ok(())
    }

    /// Looks whether another program has changed the file (DB-09), for example
    /// when the window comes to the foreground. `None` if the database is
    /// locked or hidden.
    #[must_use]
    pub fn look_job(&self) -> Option<LookJob> {
        let open = self.visible()?;
        Some(LookJob {
            file: Arc::clone(&open.file),
        })
    }

    /// Takes what another program has written into the database (DB-09), after a
    /// [`Session::look_job`] has found it. Nothing is written. `None` if nothing can be
    /// merged: the database is locked or hidden, or its content [is perhaps
    /// wrong](ReadOnly::UnprovenHeader).
    #[must_use]
    pub fn take_in_job(&self) -> Option<TakeInJob> {
        let is_wrong = self.read_only() == Some(ReadOnly::UnprovenHeader);
        let open = self.visible().filter(|_| !is_wrong)?;
        Some(TakeInJob {
            work: self.work(open),
        })
    }

    /// Removes the key and the content from memory (SEC-03).
    ///
    /// The texts are overwritten. A job that is still running keeps what it
    /// needs until it ends.
    ///
    /// # Errors
    ///
    /// [`Error::NotSaved`] if there are changes that neither the file nor [a rescued
    /// copy](Session::is_settled) has. The database stays open or hidden then.
    pub fn lock(&mut self) -> Result<()> {
        if !self.is_settled() {
            return Err(Error::NotSaved);
        }
        // Otherwise a save that is still running could bring the rescued changes into
        // the file afterwards.
        if self.is_saved() {
            self.close();
        } else {
            self.discard();
        }
        Ok(())
    }

    /// Hides the database if it cannot be locked without a loss, and locks it
    /// otherwise. For a lock that must not wait: nobody is there, and the
    /// changes can neither be saved nor rescued (SEC-01, SEC-03).
    ///
    /// The key and the changes stay in memory. Whoever wants to see or to
    /// change anything has to give the credentials again, see
    /// [`Session::reveal_job`]. Until then the session behaves as if it were
    /// locked, except that [`Session::save_job`], [`Session::rescue_job`] and
    /// [`Session::copy_job`] go on. It is locked by [`Session::saved`] or
    /// [`Session::lock_rescued`] when its file or the rescued one has every
    /// change.
    ///
    /// A proof that somebody has given before counts no longer: they have left
    /// since then.
    pub fn hide(&mut self) {
        if self.lock().is_err() {
            self.is_hidden = true;
            self.hidings += 1;
            self.end_sync();
        }
    }

    /// Checks the credentials of somebody who wants to see a hidden database.
    /// `None` if it is not hidden. Then [`Session::unlock_job`] opens it, or it
    /// is open already.
    #[must_use]
    pub fn reveal_job(&self, credentials: Credentials) -> Option<RevealJob> {
        let open = self.open.as_ref().filter(|_| self.is_hidden)?;
        Some(RevealJob {
            credentials,
            settings: Arc::clone(&open.content.settings),
            key: Arc::clone(&open.content.key),
            pass: Pass {
                file: Arc::clone(&open.file),
                hiding: self.hidings,
            },
        })
    }

    /// Takes over the result of [`RevealJob::run`]: the database is open again
    /// and has every change.
    ///
    /// Returns `false` if that is not possible any more. The changes were saved
    /// in the meantime, and the database is locked, or it was hidden once more.
    /// The user has to give the credentials again.
    pub fn revealed(&mut self, result: Revealed) -> bool {
        let Revealed(pass) = result;
        let is_valid = self.is_hidden && self.is_own(&pass.file) && pass.hiding == self.hidings;
        if is_valid {
            self.is_hidden = false;
            // A refusal counts until the next unlocking, and this is one. There are
            // changes, or it would not have been hidden.
            if self.consent == Consent::Refused {
                self.consent = Consent::Awaited;
            }
        }
        is_valid
    }

    /// Looks at the file that the user wants to delete together with the entry
    /// in the list (DB-10). The database can be open or locked.
    ///
    /// # Errors
    ///
    /// [`Error::NotSaved`] if there are changes that would be lost, see
    /// [`Session::is_settled`].
    pub fn removal_job(&self) -> Result<RemovalJob> {
        if !self.is_settled() {
            return Err(Error::NotSaved);
        }
        Ok(RemovalJob {
            path: self.path.clone(),
            known: self.open.as_ref().map(|open| Arc::clone(&open.file)),
        })
    }

    /// Moves the file to the trash after the user has agreed. The database is
    /// locked from now on, so that there can be no changes any more, and stays
    /// so if the job fails.
    ///
    /// # Errors
    ///
    /// [`Error::NotSaved`] if there are changes by now, and [`Error::Changed`]
    /// if the user was asked for another file.
    pub fn trash_job(&mut self, file: RemovableFile) -> Result<TrashJob> {
        if !file.belongs_to(&self.path) {
            return Err(Error::Changed);
        }
        self.lock()?;
        Ok(TrashJob(file))
    }

    /// Deletes the file for ever after the user has agreed to that as well. The
    /// database is locked, as with [`Session::trash_job`].
    ///
    /// # Errors
    ///
    /// Those of [`Session::trash_job`].
    pub fn delete_job(&mut self, file: WithoutTrash) -> Result<DeleteJob> {
        if !file.belongs_to(&self.path) {
            return Err(Error::Changed);
        }
        self.lock()?;
        Ok(DeleteJob(file))
    }

    /// Forgets the key and the content, whether they are saved or not.
    fn close(&mut self) {
        self.end_sync();
        self.open = None;
        self.is_hidden = false;
    }

    /// Locks and throws away the changes that the file does not have. Only for
    /// the user who has decided so.
    ///
    /// A hidden database can be discarded as well. Whoever does that has not
    /// shown that it is theirs, so the user interface asks a question of its
    /// own that says what will be lost.
    ///
    /// A [`SaveJob`] that is still running stops and leaves the file as it is;
    /// its result is [`Error::Discarded`]. If it is just renaming the new file,
    /// it is too late for that: the file has the changes then, and the result
    /// of the job is an ordinary [`Saved`]. The user can take them back from
    /// the history of the entries. The caller does not have to wait for the
    /// job in either case.
    pub fn discard(&mut self) {
        if let Some(open) = &self.open {
            open.file.give_up();
        }
        self.close();
        self.revision = self.saved;
    }

    /// What the working copy has replaced since it was opened last, or `None` if
    /// it never was.
    pub(crate) fn journal(&self) -> Option<&Journal> {
        self.journal.as_ref()
    }

    fn is_own(&self, file: &Arc<Latest<StoredFile>>) -> bool {
        let open = self.open.as_ref();
        open.is_some_and(|open| Arc::ptr_eq(&open.file, file))
    }
}

mod conversion;
mod relocation;
mod sync;
mod take_in;

pub use conversion::{Conversion, ReadOnly};

use conversion::Consent;

#[cfg(test)]
mod conversion_tests;
#[cfg(test)]
mod foreign_tests;
#[cfg(test)]
mod hidden_tests;
#[cfg(all(test, target_os = "linux"))]
mod memory_tests;
#[cfg(test)]
mod tests;
