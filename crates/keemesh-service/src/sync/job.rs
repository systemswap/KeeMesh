//! One sync of an open database.

use std::{path::PathBuf, sync::Arc};

use keemesh_core::{
    crypto::Control,
    kdbx::{Confirmed, Limits},
};
use keemesh_platform::Asking;
use keemesh_sync::{
    procedure,
    status::{Problem, Status},
    summary::Summary,
};

use super::{
    NetworkRules, SessionOwner, SignIns, SyncDone, SyncResult, SyncTarget, TargetState,
    side::{Notes, Side},
    stop::{Stop, Travel},
    visit::Visitor,
};
use crate::{
    JobControl,
    keys::KeyRing,
    storage::{Latest, StepWatch, StoredFile},
};

/// What a sync is to do.
pub struct SyncRequest {
    /// The targets, usually all of [`crate::config::Config::sync_targets`]. If
    /// there is none, the working copy is still saved, and merged with what
    /// another program has written into it (DB-09).
    pub targets: Vec<SyncTarget>,
    /// Which targets may be asked.
    pub rules: Arc<dyn NetworkRules>,
    /// The passwords for the servers.
    pub sign_ins: Arc<SignIns>,
    /// Whether the user has asked for this sync. Only then a server that has
    /// refused the login is asked once more (NET-24).
    pub is_by_hand: bool,
    /// The costs of key derivations to which the user has agreed (KDBX-07).
    pub confirmed: Confirmed,
    /// Whether the user has agreed that a working copy of version 3 becomes one
    /// of version 4 with the next save (KDBX-02). Without that, such a database
    /// is not synced: what comes from the targets could not be saved.
    pub may_convert: bool,
}

/// Brings a database and its targets together. From
/// [`crate::Session::sync_job`].
pub struct SyncJob {
    pub(crate) request: SyncRequest,
    pub(crate) file: Arc<Latest<StoredFile>>,
    /// The working copy.
    pub(crate) path: PathBuf,
    pub(crate) keys: Arc<KeyRing>,
    pub(crate) control: Arc<JobControl>,
    pub(crate) watch: Arc<StepWatch>,
}

impl std::fmt::Debug for SyncJob {
    /// Without any name or path.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncJob").finish_non_exhaustive()
    }
}

impl SyncJob {
    /// Runs the job in a thread of its own. It needs `owner` for a few short
    /// visits, see [`super::Visit`], and has to end with
    /// [`crate::Session::synced`].
    ///
    /// An error at one target does not stop the others (SYNC-29).
    pub fn run(self, owner: &dyn SessionOwner) -> SyncDone {
        let mut side = Side {
            visitor: Visitor {
                owner,
                control: Arc::clone(&self.control),
            },
            file: self.file,
            path: self.path.clone(),
            keys: self.keys,
            confirmed: self.request.confirmed,
            may_convert: self.request.may_convert,
            watch: Arc::clone(&self.watch),
            notes: Notes::default(),
            targets: Vec::new(),
        };
        // Before the first target is asked: that can take long, and the changes
        // of the user do not wait for it.
        let failed = TargetState::Asked(Status::Failed(Problem::WorkingCopy));
        let is_saved = side.settle().is_ok();
        let travel = Travel {
            working_copy: &self.path,
            rules: &*self.request.rules,
            watch: &self.watch,
            sign_ins: &self.request.sign_ins,
            // The user has just unlocked the database or works with it.
            asking: Asking::Allowed,
            is_by_hand: self.request.is_by_hand,
            control: &*self.control,
        };
        let find = |target| {
            if is_saved {
                Stop::find(target, &travel)
            } else {
                // Nothing is sent, so it would be asked for nothing.
                Stop::skip(target, failed.clone())
            }
        };
        let mut stops: Vec<Stop> = self.request.targets.into_iter().map(find).collect();

        let mut reports = Vec::new();
        let mut news = Summary::default();
        if is_saved {
            let asked = stops.iter().filter(|stop| stop.is_asked());
            side.targets = asked.map(Stop::id).collect();
            let jobs = stops.iter_mut().filter_map(Stop::job).collect();
            let limit = Limits::DESKTOP.file_size;
            let outcome = procedure::sync(&mut side, jobs, limit, &*self.control);
            (reports, news) = (outcome.targets, outcome.summary);
        }
        let Notes {
            mut summary,
            saved,
            problem,
            working_copy,
        } = side.notes;
        summary.append(&news);
        let mut reports = reports.into_iter();
        let targets = stops.into_iter().map(|stop| {
            let report = stop.is_asked().then(|| reports.next()).flatten();
            stop.result(report)
        });
        let mut result = SyncResult {
            targets: targets.collect(),
            summary,
            saved,
            problem,
            working_copy,
        };
        if self.control.is_cancelled() {
            // The working copy is all right. It was only not wanted any more.
            result.problem = None;
            for target in result.targets.iter_mut().filter(|it| it.state == failed) {
                target.state = TargetState::Asked(Status::Cancelled);
            }
        }
        SyncDone {
            result,
            sync: self.control,
        }
    }
}
