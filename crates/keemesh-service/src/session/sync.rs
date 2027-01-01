//! The part of a session in a sync (SYNC-06, SYNC-25).

use std::sync::Arc;

use keemesh_core::crypto::Control;
use keemesh_sync::local::{Adopted, Revision};

use super::Session;
use crate::{
    JobControl,
    error::{Error, Result},
    jobs::Content,
    storage::no_watch,
    sync::{
        CatchUpJob, MergeResult, NetworkRules, SignIns, SyncDone, SyncJob, SyncRequest, SyncResult,
        SyncTarget, Visit,
    },
};

/// The content of an open database at a moment.
#[derive(Debug)]
pub(crate) struct Snapshot {
    pub(crate) content: Content,
    pub(crate) revision: u64,
}

impl Session {
    /// Brings the database and its targets together, or `None` if a sync is
    /// running already (SYNC-06). [`crate::sync::Schedule`] remembers what has
    /// to follow it.
    ///
    /// # Errors
    ///
    /// [`Error::Locked`], also for a hidden database, and [`Error::ReadOnly`]:
    /// nothing may be merged into one whose content is perhaps wrong.
    pub fn sync_job(&mut self, request: SyncRequest) -> Result<Option<SyncJob>> {
        if self.is_syncing() {
            return Ok(None);
        }
        let open = self.visible().ok_or(Error::Locked)?;
        if self.is_read_only() {
            return Err(Error::ReadOnly);
        }
        let control = Arc::new(JobControl::default());
        let job = SyncJob {
            request,
            file: Arc::clone(&open.file),
            path: self.path.clone(),
            keys: Arc::clone(&open.keys),
            control: Arc::clone(&control),
            watch: Arc::new(no_watch),
        };
        self.sync = Some(control);
        Ok(Some(job))
    }

    /// Sends changes of a locked database that have not arrived yet (SYNC-07).
    /// `None` if it is open, because then a sync does more, or if a job is running
    /// already. Unlocking cancels it.
    pub fn catch_up_job(
        &mut self,
        targets: Vec<SyncTarget>,
        rules: Arc<dyn NetworkRules>,
        sign_ins: Arc<SignIns>,
    ) -> Option<CatchUpJob> {
        if self.open.is_some() || self.is_syncing() {
            return None;
        }
        let control = Arc::new(JobControl::default());
        self.sync = Some(Arc::clone(&control));
        Some(CatchUpJob {
            path: self.path.clone(),
            targets,
            rules,
            sign_ins,
            control,
            watch: Arc::new(no_watch),
        })
    }

    /// Whether a sync is running. It counts until [`Session::synced`], also after
    /// it was cancelled.
    #[must_use]
    pub fn is_syncing(&self) -> bool {
        self.sync.is_some()
    }

    /// Cancels the sync that is running. It ends within seconds and still says
    /// what it has done until then.
    pub fn cancel_sync(&self) {
        if let Some(sync) = &self.sync {
            sync.cancel();
        }
    }

    /// Lets a sync do its short work with the database. It takes no longer than
    /// copying and comparing the database.
    ///
    /// Returns whether the content has changed, so that everything has to be
    /// shown anew. The visit of a sync that does not belong to the open database
    /// any more is dropped, which ends that sync.
    pub fn receive(&mut self, visit: Visit) -> bool {
        let is_own = self.sync.as_ref();
        let is_own = is_own.is_some_and(|sync| Arc::ptr_eq(sync, &visit.sync));
        let Some(before) = self.visible().map(address).filter(|_| is_own) else {
            return false;
        };
        if visit.sync.is_cancelled() {
            return false;
        }
        (visit.act)(self);
        self.visible().map(address) != Some(before)
    }

    /// Takes over the end of a sync. [`crate::config::Config::note_sync`]
    /// remembers the result, and the configuration has to be saved then.
    ///
    /// `None` if the database was locked, hidden or opened again since the sync
    /// began. What it has done at the targets is found out by the next one.
    pub fn synced(&mut self, done: SyncDone) -> Option<SyncResult> {
        let is_own = self.sync.as_ref();
        if !is_own.is_some_and(|sync| Arc::ptr_eq(sync, &done.sync)) {
            return None;
        }
        self.sync = None;
        Some(done.result)
    }

    /// Forgets a sync that has ended without a result, because its thread could
    /// not be started or has broken off. Otherwise it would count as running for
    /// ever. What it has done at the targets is found out by the next one.
    pub fn sync_lost(&mut self) {
        self.end_sync();
    }

    /// Cancels a sync and forgets it.
    pub(super) fn end_sync(&mut self) {
        if let Some(sync) = self.sync.take() {
            sync.cancel();
        }
    }

    /// The present state. It shares the memory with the database.
    ///
    /// # Errors
    ///
    /// [`Error::Locked`].
    pub(crate) fn snapshot(&mut self) -> Result<Snapshot> {
        let open = self.visible().ok_or(Error::Locked)?;
        Ok(Snapshot {
            content: open.content.clone(),
            revision: self.revision,
        })
    }

    /// Puts the result of a merge in the place of the content, if this is still
    /// the state with the number `basis`. Otherwise the result comes back.
    ///
    /// For a merge with the own file, a state of which this file lacks anything gets
    /// a new number even if the content is the old one: it has to be written again,
    /// and a save that began earlier must not do it.
    ///
    /// Also returns the old content, so that it goes away in another thread.
    pub(crate) fn take_over_merged(
        &mut self,
        basis: u64,
        merged: MergeResult,
        is_own_file: bool,
    ) -> Result<(Adopted, Option<Content>), Box<MergeResult>> {
        let is_visible = self.visible().is_some();
        let open = self.open.as_mut().filter(|_| is_visible);
        let Some(open) = open.filter(|_| self.revision == basis) else {
            return Err(Box::new(merged));
        };
        let needs_file = is_own_file && merged.is_other_incomplete;
        let has_new_number = merged.content.is_some() || needs_file;
        let old = merged
            .content
            .map(|content| std::mem::replace(&mut open.content, content));
        self.revision += u64::from(has_new_number);
        let adopted = Adopted {
            changes: merged.changes,
            log: merged.log,
            is_target_behind: merged.is_other_behind,
            is_target_incomplete: merged.is_other_incomplete,
            revision: Revision(self.revision),
        };
        Ok((adopted, old))
    }

    /// The working copy has the state with this number.
    pub(crate) fn note_written(&mut self, revision: u64) {
        self.saved = self.saved.max(revision);
    }
}

/// Another content is in another place as long as the old one exists.
fn address(open: &super::Unlocked) -> *const keemesh_core::model::Database {
    Arc::as_ptr(&open.content.database)
}
