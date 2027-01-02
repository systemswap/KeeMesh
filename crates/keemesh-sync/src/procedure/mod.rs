//! The procedure of a sync: collect from all targets, then distribute to all
//! (SYNC-33).
//!
//! 1. **Collect.** Every target is asked whether anything is new. If so, the
//!    file is loaded, opened and merged into the open database. A file that the
//!    working copy certainly includes is an older state, and nothing is merged.
//! 2. **Save.** The working copy gets everything that is new.
//! 3. **Distribute.** Every target that lacks something gets the bytes of the
//!    working copy, and has to prove that it has them.
//!
//! If another device was faster at a target, it begins again there. If something
//! new comes to light that way, the targets that were done before get it as
//! well.
//!
//! What is remembered of a target changes only after the proof. Whatever
//! happens before, an error or the end of the program, the next sync finds the
//! old knowledge, looks at the target and finds out how it really is.

mod access;
mod leftovers;
mod locked;
mod names;
mod run;
mod sending;

use std::fmt;

pub use locked::{LockedCopy, send_while_locked};
pub use names::{looks_temporary, temporary as temporary_name};

use self::run::{Run, Sendable};
use crate::{
    decide::Agreed,
    fingerprint::{Checksum, Known, SaveMark, Sent},
    local::{Local, WorkingCopy, WorkingCopyFailed},
    status::Status,
    summary::Summary,
    target::{Control, Target},
};

/// How often a file is sent to a target in one sync.
const ATTEMPTS: u8 = 3;

/// How often a target is looked at again although nothing was sent: because
/// another device was faster, or because another target had something new. Every
/// time can cost a few seconds of waiting, and two devices must not keep each
/// other busy for ever.
const RESTARTS: u8 = 5;

/// A target and what is known about it.
pub struct Job<'t> {
    /// The target.
    pub target: &'t mut dyn Target,
    /// What is remembered of it.
    pub known: Known,
    /// What the user has agreed to for it.
    pub agreed: Agreed,
    /// Whether the file is overwritten directly instead of being replaced by
    /// another one, because the target cannot rename files (SYNC-26b).
    pub overwrites_directly: bool,
}

impl fmt::Debug for Job<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Job")
            .field("known", &self.known)
            .field("agreed", &self.agreed)
            .field("overwrites_directly", &self.overwrites_directly)
            .finish_non_exhaustive()
    }
}

/// How a sync with a target has ended.
#[derive(Debug, Clone)]
pub struct Report {
    /// How the target stands.
    pub status: Status,
    /// What has to be remembered of it from now on.
    pub known: Known,
    /// Whether the target has got a new file.
    pub has_written: bool,
    /// Whether it has got one without checking itself that nobody else has written
    /// in the same moment (SYNC-27a).
    pub was_unchecked: bool,
}

/// How a sync has ended.
#[derive(Debug, Clone)]
pub struct Outcome {
    /// One report for every target, in the order of the jobs.
    pub targets: Vec<Report>,
    /// What is different in the database. It is right even if every target has
    /// failed afterwards.
    pub summary: Summary,
}

/// Brings a database and its targets together.
///
/// `limit` is the size of the largest file that is loaded (KDBX-07).
///
/// An error at one target does not stop the others (SYNC-29).
pub fn sync<'t, L: Local>(
    local: &mut L,
    jobs: Vec<Job<'t>>,
    limit: u64,
    control: &'t dyn Control,
) -> Outcome {
    let mut summary = Summary::default();
    let runs = jobs.into_iter().map(|job| Run::new(job, limit, control));
    let mut runs: Vec<Run<'_>> = runs.collect();

    let mut working_copy = local.working_copy();
    while let Ok(known) = &working_copy
        && runs.iter().any(Run::is_open)
    {
        for run in runs.iter_mut().filter(|run| run.is_open()) {
            run.collect(local, *known, &mut summary);
        }
        if runs.iter().any(Run::is_waiting) {
            working_copy = distribute(local, *known, &mut runs);
        }
    }
    Outcome {
        targets: runs.into_iter().map(Run::report).collect(),
        summary,
    }
}

/// Saves what was collected and sends it to every target that lacks something.
/// `before` is the working copy until then. Returns the new one.
fn distribute<L: Local>(
    local: &mut L,
    before: WorkingCopy,
    runs: &mut [Run<'_>],
) -> Result<WorkingCopy, WorkingCopyFailed> {
    let saved = local.save()?;
    let copy = Sendable {
        file: &saved.file,
        checksum: Checksum::of(&saved.file),
        is_old_format: saved.is_old_format,
    };
    for run in &mut *runs {
        run.note_save(before.checksum, copy.checksum);
    }
    for (number, run) in runs.iter_mut().enumerate() {
        let note = &mut |sent: &Sent| local.about_to_send(number, sent);
        run.distribute(copy, saved.revision, note);
    }
    // Those that had everything before lack what is new now.
    for run in runs {
        run.reopen_unless(copy.checksum);
    }
    Ok(WorkingCopy {
        checksum: copy.checksum,
        is_old_format: copy.is_old_format,
        mark: SaveMark::of(copy.file),
    })
}
