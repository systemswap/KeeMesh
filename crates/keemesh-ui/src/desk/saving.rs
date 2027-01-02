//! The one way from a change to the file (DB-08, ARC-05).
//!
//! A change is in memory first, then a job writes the file. Until that has
//! succeeded, the tab says that it has not.

use keemesh_core::model::{Database, Time};
use keemesh_platform::Moment;
use keemesh_service::{
    AfterFailure, Conversion, Error, NextStep, Occasion, RETRY_AFTER, SaveReport, Saved,
    after_failed_save, config::MessageKind, next_step,
};

use super::{Desk, tab::TabId};
use crate::{generated::Topic, presenter::problem};

/// Where the changes of a database are on their way to the file.
#[derive(Default)]
pub(super) struct Saving {
    is_running: bool,
    /// Whether every save waits, because the database is on its way to another
    /// file.
    is_held: bool,
    /// A copy is being written into the data folder, until the database is
    /// locked or that has failed.
    pub(super) is_rescuing: bool,
    /// The state has changed since the job was started, and that has to be
    /// saved as well.
    again: bool,
    /// The code of the error of the last save, until one succeeds.
    failed: Option<String>,
    failed_at: Option<Moment>,
}

impl Saving {
    /// The code of the error if the last save has failed.
    pub(super) fn failure(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    pub(super) fn is_running(&self) -> bool {
        self.is_running
    }

    /// Whether the changes are on their way to a place where they are safe.
    pub(super) fn is_under_way(&self) -> bool {
        self.is_running || self.is_rescuing || self.is_held
    }

    /// Lets every save wait until [`Saving::release`].
    pub(super) fn hold(&mut self) {
        self.is_held = true;
    }

    /// Saves are possible again. Returns whether one has waited.
    pub(super) fn release(&mut self) -> bool {
        self.is_held = false;
        std::mem::take(&mut self.again)
    }

    /// For a database that is locked now. A job that still runs reports its
    /// end later.
    pub(super) fn forget(&mut self) {
        self.again = false;
        self.succeeded();
    }

    /// The file has every change, whoever has written them.
    pub(super) fn succeeded(&mut self) {
        self.failed = None;
        self.failed_at = None;
    }

    /// Remembers that the changes are still not in the file.
    pub(super) fn note_failure(&mut self, code: &str, now: Moment) {
        self.again = false;
        self.failed = Some(code.to_owned());
        self.failed_at = Some(now);
    }

    fn is_time_to_retry(&self, now: Moment) -> bool {
        let is_over = |at: Moment| now.since(at) >= RETRY_AFTER;
        !self.is_running && !self.is_held && self.failed_at.is_some_and(is_over)
    }
}

impl Desk {
    /// Changes a database. This is the only place where that happens. The
    /// error is a code for the window; nothing has changed then.
    pub(super) fn change<T>(
        &mut self,
        id: TabId,
        change: impl FnOnce(&mut Database, Time) -> keemesh_core::Result<T>,
    ) -> Result<T, &'static str> {
        let tab = self.tab_mut(id).ok_or_else(|| Error::Locked.code())?;
        let result = tab.session.change(change).map_err(|error| error.code())?;
        if tab.unsaved_since.is_none() && !tab.session.is_saved() {
            tab.unsaved_since = Some(Time::now());
        }
        self.save_if_due(id, Occasion::Change);
        self.check_similar_names(id);
        self.refresh(id);
        Ok(result)
    }

    /// Saves if the service says so for this occasion.
    pub(super) fn save_if_due(&mut self, id: TabId, occasion: Occasion) {
        let Some(tab) = self.tab(id) else { return };
        if next_step(occasion, &self.config.settings, &tab.session) == NextStep::Save {
            self.save(id);
        }
    }

    /// Writes the file in another thread. While a job runs, further changes
    /// wait and are saved together.
    ///
    /// Nothing happens as long as the file must not be written (KDBX-02). The answer of
    /// the user says how it goes on.
    pub(super) fn save(&mut self, id: TabId) {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else {
            return;
        };
        if tab.saving.is_running || tab.saving.is_held {
            tab.saving.again = true;
            return;
        }
        if tab.session.conversion().is_some() {
            return;
        }
        if let Ok(Some(job)) = tab.session.save_job() {
            tab.saving.is_running = true;
            self.jobs.run(
                move || job.run(),
                move |desk, result| desk.save_ended(id, result),
            );
        }
    }

    fn save_ended(&mut self, id: TabId, result: Option<keemesh_service::Result<Saved>>) {
        // It can only be gone if the user has thrown the changes away.
        let Some(tab) = self.tab_mut(id) else { return };
        if tab.is_being_revealed() {
            // The end of the save locks a hidden database.
            tab.held
                .push(Box::new(move |desk| desk.save_ended(id, result)));
            return;
        }
        tab.saving.is_running = false;
        let mut has_merged = false;
        let failure = match result {
            Some(Ok(saved)) => {
                let report = tab.session.saved(saved);
                has_merged = matches!(report, SaveReport::Merged { .. });
                tab.saving.succeeded();
                self.report_save(id, report);
                self.note_save(id);
                None
            }
            Some(Err(Error::Discarded)) => None,
            Some(Err(error)) => Some(error.code()),
            None => Some(problem::JOB_LOST),
        };
        if let Some(code) = failure {
            self.save_failed(id, code);
            self.go_on_relocating(id);
            return;
        }
        let Some(tab) = self.tab_mut(id) else { return };
        if tab.session.is_saved() {
            tab.unsaved_since = None;
        }
        if tab.hidden_for.is_some() && tab.is_locked() {
            // It was hidden, and now nothing keeps it in memory any more.
            let occasion = tab.leaving.unwrap_or(Occasion::Lock);
            self.locked(id, occasion);
            return;
        }
        // Changes that were made while the job ran, or the merged state for which the
        // file had to make room first.
        let again = std::mem::take(&mut tab.saving.again) || has_merged;
        // A file that must not be written waits for an answer, and so does the way out.
        let may_save = tab.session.conversion().is_none();
        if again && may_save && !tab.session.is_saved() {
            self.save(id);
            return;
        }
        self.save_if_due(id, Occasion::Change);
        self.go_on_relocating(id);
        self.go_on_leaving(id);
        self.invite_if_due(id);
    }

    fn save_failed(&mut self, id: TabId, code: &'static str) {
        let now = self.now();
        let Some(tab) = self.tab_mut(id) else { return };
        if tab.is_locked() {
            return;
        }
        tab.has_finished_change = false;
        if tab.session.conversion().is_some() {
            // The file has become one of the old format while this save was on its way.
            // That is a question and no failure.
            self.go_on_leaving(id);
            return;
        }
        tab.saving.note_failure(code, now);
        if let Some(occasion) = tab.leaving {
            match after_failed_save(occasion) {
                // Trying again is of no use, and a hidden database asks nobody. The file
                // stays as it is (KDBX-02).
                _ if code == Error::OldFormat.code() => self.rescue(id),
                AfterFailure::Tell => self.cannot_leave(id, occasion, code),
                AfterFailure::Rescue => self.rescue(id),
            }
        }
    }

    /// Tells what the user should know about a save that has succeeded.
    pub(super) fn report_save(&mut self, id: TabId, report: SaveReport) {
        let Some(tab) = self.tab_mut(id) else { return };
        if report != SaveReport::Done {
            // It has just been dealt with, and its advice would be wrong now.
            tab.notices
                .retain(|notice| notice.topic != Topic::ChangedOutside);
            // There is something to read or to do now.
            tab.has_finished_change = false;
        }
        match report {
            SaveReport::Merged { has_news } => self.report_merge(id, has_news),
            SaveReport::SavedBeside(beside) => {
                let original = tab.session.original_path().unwrap_or(&beside).to_owned();
                tab.name = beside
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                self.config.register_beside(&original, &beside);
                self.keep_message(id, MessageKind::SavedBeside, &original);
            }
            SaveReport::Recreated => {
                let path = tab.session.path().to_owned();
                self.keep_message(id, MessageKind::Recreated, &path);
            }
            // `SaveReport` can grow; a new report needs a text of its own.
            _ => {}
        }
    }

    /// Tries failed saves again after a while. The disk may have space again,
    /// or the drive is back.
    pub(super) fn retry_saves(&mut self, now: Moment) {
        // While somebody proves that they may see a hidden database, nothing is
        // begun that would lock it. The next second is soon enough.
        let due = |tab: &&super::Tab| {
            !tab.is_locked() && !tab.unlock.is_running() && tab.saving.is_time_to_retry(now)
        };
        let due: Vec<TabId> = self.tabs.iter().filter(due).map(|tab| tab.id).collect();
        for id in due {
            self.retry_save(id);
        }
    }

    /// Tries a failed save again, and what was to follow it.
    pub(super) fn retry_save(&mut self, id: TabId) {
        let Some(tab) = self.tab_mut(id) else { return };
        tab.saving.failed_at = None;
        // The user has decided to save already and is not asked again.
        if tab.session.is_settled() {
            self.go_on_leaving(id);
        } else if tab.session.conversion() == Some(Conversion::Refused) {
            // It was the copy that could not be written.
            self.rescue(id);
        } else {
            self.save(id);
        }
    }
}
