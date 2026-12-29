//! Sending changes of a locked database (SYNC-07).

use std::{path::PathBuf, sync::Arc};

use keemesh_core::kdbx::Limits;
use keemesh_platform::Asking;
use keemesh_sync::{
    fingerprint::Checksum,
    procedure::{LockedCopy, send_while_locked},
    status::Status,
    summary::Summary,
};

use super::{
    NetworkRules, SignIns, SyncDone, SyncResult, SyncTarget, TargetState,
    side::is_old_format,
    stop::{Stop, Travel},
};
use crate::{
    JobControl,
    error::{Error, Result},
    storage::{StepWatch, StoredFile},
};

/// Sends the working copy to the targets that do not have it yet, without a key.
/// From [`crate::Session::catch_up_job`].
///
/// A target gets it only if it certainly still has the version that is in the
/// working copy. In every other case its state is
/// [`Status::Locked`](super::Status::Locked): the user has to unlock the
/// database, and it is merged.
pub struct CatchUpJob {
    pub(crate) path: PathBuf,
    pub(crate) targets: Vec<SyncTarget>,
    pub(crate) rules: Arc<dyn NetworkRules>,
    pub(crate) sign_ins: Arc<SignIns>,
    pub(crate) control: Arc<JobControl>,
    pub(crate) watch: Arc<StepWatch>,
}

impl std::fmt::Debug for CatchUpJob {
    /// Without any name or path.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CatchUpJob").finish_non_exhaustive()
    }
}

impl CatchUpJob {
    /// Runs the job in a thread of its own. It has to end with
    /// [`crate::Session::synced`].
    ///
    /// Only the targets that were asked are in the result. If nothing is pending
    /// for one of them, nothing new is known about it.
    pub fn run(self) -> SyncDone {
        let (targets, working_copy, problem) = match self.read() {
            Ok(copy) => (self.send(&copy), Some(copy.checksum), None),
            Err(error) => (Vec::new(), None, Some(error)),
        };
        SyncDone {
            result: SyncResult {
                targets,
                summary: Summary::default(),
                saved: None,
                problem,
                working_copy,
            },
            sync: self.control,
        }
    }

    fn read(&self) -> Result<WorkingCopy> {
        let read = StoredFile::read(&self.path, Limits::DESKTOP.file_size);
        let (file, _) = read.map_err(|error| Error::read(&error))?;
        Ok(WorkingCopy {
            is_old_format: is_old_format(&file)?,
            checksum: Checksum::of(&file),
            file,
        })
    }

    fn send(&self, copy: &WorkingCopy) -> Vec<super::TargetResult> {
        let locked = LockedCopy {
            file: &copy.file,
            is_old_format: copy.is_old_format,
        };
        let pending = self.targets.iter();
        let pending = pending.filter(|target| target.known.is_pending(copy.checksum));
        let travel = Travel {
            working_copy: &self.path,
            rules: &*self.rules,
            watch: &self.watch,
            sign_ins: &self.sign_ins,
            // The screen can be locked, and nobody waits for this.
            asking: Asking::Never,
            is_by_hand: false,
            control: &*self.control,
        };
        let results = pending.map(|target| {
            let control = &*self.control;
            let mut stop = Stop::find(target.clone(), &travel);
            let limit = Limits::DESKTOP.file_size;
            let job = stop.job();
            let report = job.and_then(|job| send_while_locked(job, locked, limit, control));
            let mut result = stop.result(report);
            // The password comes with the next unlocking, or is asked then.
            if result.state == TargetState::NoPassword {
                result.state = TargetState::Asked(Status::Locked);
            }
            result
        });
        results.collect()
    }
}

struct WorkingCopy {
    file: Vec<u8>,
    checksum: Checksum,
    is_old_format: bool,
}
