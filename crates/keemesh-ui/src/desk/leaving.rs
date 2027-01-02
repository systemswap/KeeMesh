//! Locking and closing databases without losing anything (SEC-03, DB-08a).
//!
//! A database is left step by step: what is in the editor, then the changes
//! that the file does not have, then the lock. Each step can need the user or
//! a job in another thread; after it, [`Desk::go_on_leaving`] looks what is
//! still to be done.

use keemesh_service::{Error, NextStep, Occasion, Rescued, next_step};

use super::{
    Desk, Place,
    questions::{Pending, Subject},
    tab::{AtTheEnd, TabId},
};
use crate::{generated::Question, presenter::problem};

/// Whether the tab stays, with a locked database. Whoever locks does not want
/// the content to be seen while the file is still being written.
fn is_lock(occasion: Occasion) -> bool {
    !matches!(occasion, Occasion::Close | Occasion::Quit)
}

impl Desk {
    /// Starts to lock or close a database.
    pub(super) fn leave(&mut self, id: TabId, mut occasion: Occasion) {
        let Some(tab) = self.tab_mut(id) else { return };
        // A proof counts no longer when the database is locked once more.
        tab.unlock.cancel();
        if tab.is_locked() {
            if occasion == Occasion::Close {
                self.remove_tab(id);
            }
            return;
        }
        // An automatic lock counts for more than one by hand: nobody is there.
        if is_lock(occasion)
            && let Some(earlier) = tab.hidden_for.filter(|earlier| !earlier.is_attended())
        {
            occasion = earlier;
        }
        tab.leaving = Some(occasion);
        self.drop_wish(id);
        self.go_on_leaving(id);
    }

    /// Starts to lock every database that is open. None is opened by work that
    /// is still going on: nobody may be there any more to see it.
    pub(super) fn lock_all(&mut self, occasion: Occasion) {
        for tab in &mut self.tabs {
            tab.unlock.cancel();
        }
        self.new_database.lock_when_created();
        self.secrets.clear();
        self.path_request = None;
        if !occasion.is_attended() {
            // Nobody answers any more, and a dialog can show a password.
            self.questions.clear();
            self.doomed = None;
            self.save_dialog_without_asking();
            self.close_dialogs_without_asking();
            self.is_quitting = false;
        }
        let open = self
            .tabs
            .iter()
            .filter(|tab| !tab.is_locked())
            .map(|tab| tab.id);
        for id in open.collect::<Vec<_>>() {
            self.leave(id, occasion);
        }
    }

    /// Does the next step for a database that is being left, if there is one.
    pub(super) fn go_on_leaving(&mut self, id: TabId) {
        let Some(tab) = self.tab(id) else { return };
        let Some(occasion) = tab.leaving else { return };
        if self.is_asking_about(id) {
            return;
        }
        if let Some(editor) = &tab.editor {
            let has_entered = editor.draft.is_changed();
            if editor.is_changed() && !is_lock(occasion) {
                self.show_tab(id);
                self.ask(Pending::about(Question::LeaveEditor, Subject::Tab(id)));
                return;
            }
            // Locking takes over what was entered (SEC-03).
            if has_entered && let Err(code) = self.save_editor_without_asking(id) {
                // It stays in memory with the database, and is there again when
                // the database is.
                self.hide(id, occasion);
                self.cannot_leave(id, occasion, code);
                return;
            }
            if let Some(tab) = self.tab_mut(id) {
                tab.editor = None;
            }
        }
        if self.waits_for_conversion(id, occasion) {
            return;
        }
        let Some(tab) = self.tab(id) else { return };
        let is_waiting = tab.is_waiting();
        match next_step(occasion, &self.config.settings, &tab.session) {
            NextStep::Nothing => {
                if !self.waits_for_last_sync(id, occasion) {
                    self.left(id, occasion);
                }
            }
            // Whoever has locked a database that is hidden now has decided
            // already that its changes are saved.
            NextStep::Ask if !is_waiting => {
                self.show_tab(id);
                let question = match occasion {
                    Occasion::Close => Question::UnsavedClose,
                    Occasion::Quit => Question::UnsavedQuit,
                    _ => Question::UnsavedLock,
                };
                self.ask(Pending::about(question, Subject::Tab(id)));
            }
            NextStep::Save | NextStep::Ask => self.save_and_leave(id),
        }
    }

    /// Saves and goes on when the file has the changes.
    pub(super) fn save_and_leave(&mut self, id: TabId) {
        let Some(tab) = self.tab(id) else { return };
        if tab.session.is_saved() {
            self.go_on_leaving(id);
            return;
        }
        if let Some(occasion) = tab.leaving {
            self.hide_before_lock(id, occasion);
        }
        self.save(id);
    }

    /// Hides the content if its tab stays. There is still work to do before the lock.
    pub(super) fn hide_before_lock(&mut self, id: TabId, occasion: Occasion) {
        if is_lock(occasion) {
            self.hide(id, occasion);
        }
    }

    /// Takes the content away from the screen and out of reach while it is
    /// still needed in memory. Only the master key brings it back.
    fn hide(&mut self, id: TabId, occasion: Occasion) {
        let Some(tab) = self.tab_mut(id) else { return };
        tab.hidden_for = Some(occasion);
        if tab.has_content() {
            tab.session.hide();
            self.conceal(id);
        }
    }

    /// The user goes back: the database stays as it is. If its content is
    /// hidden, it goes on waiting for its lock.
    pub(super) fn stay(&mut self, id: TabId) {
        if let Some(tab) = self.tab_mut(id) {
            tab.leaving = tab.hidden_for;
            tab.sync.farewell = None;
        }
        self.drop_wish(id);
        // One "back" stops the end of the program.
        self.call_off_the_end();
    }

    /// The program does not end after all. What the user has decided about its
    /// databases has not happened yet.
    pub(super) fn call_off_the_end(&mut self) {
        if !self.is_quitting || self.has_quit {
            return;
        }
        self.is_quitting = false;
        self.questions.clear();
        for tab in &mut self.tabs {
            tab.at_the_end = None;
            tab.sync.farewell = None;
            if tab.leaving == Some(Occasion::Quit) {
                tab.leaving = tab.hidden_for;
            }
        }
    }

    /// The user throws away the changes of a database for good.
    pub(super) fn discard(&mut self, id: TabId) {
        let Some(tab) = self.tab_mut(id) else { return };
        match tab.leaving {
            Some(Occasion::Quit) => {
                tab.at_the_end = Some(AtTheEnd::Discard);
                self.end_if_ready();
            }
            occasion => {
                tab.session.discard();
                self.locked(id, occasion.unwrap_or(Occasion::Lock));
            }
        }
    }

    /// Takes over the results that had to wait for a check of the key.
    pub(super) fn take_held_results(&mut self) {
        let is_ready = |tab: &&mut super::Tab| !tab.held.is_empty() && !tab.unlock.is_running();
        let ready = self.tabs.iter_mut().filter(is_ready);
        let held: Vec<_> = ready
            .flat_map(|tab| std::mem::take(&mut tab.held))
            .collect();
        if held.is_empty() {
            return;
        }
        for take_over in held {
            take_over(self);
        }
        self.end_if_ready();
    }

    /// Everything is in the file, or in a copy if the file must not be written: the
    /// database can be locked.
    fn left(&mut self, id: TabId, occasion: Occasion) {
        let Some(tab) = self.tab_mut(id) else { return };
        if occasion == Occasion::Quit {
            tab.at_the_end = Some(AtTheEnd::Lock);
            self.end_if_ready();
            return;
        }
        let is_in_copy = !tab.session.is_saved();
        match tab.session.lock() {
            Ok(()) => {
                self.locked(id, occasion);
                if is_in_copy {
                    self.show_copy_after_lock(id);
                }
            }
            // The service has the last word about what is saved.
            Err(error) => self.cannot_leave(id, occasion, error.code()),
        }
    }

    /// Removes everything from the screen that comes from the content of a
    /// database.
    fn conceal(&mut self, id: TabId) {
        // A database that waits for its save is locked while the user works with
        // another one: only what belongs to it goes.
        let is_shown = self.current_tab() == Some(id);
        if is_shown || self.copied_from == Some(id) {
            // An error here comes back at the next tick, see `SecretClipboard`.
            let _ = self.clipboard.clear();
        }
        if is_shown {
            self.secrets.clear();
        }
        self.close_dialogs_of(id);
        self.icon_list.forget(id);
        if self.place == Place::Preferences {
            // The page stays, but what was typed there can be the name of an
            // icon. On other pages, `show` does this.
            self.window().invoke_forget_typed_text(true);
        }
        if let Some(tab) = self.tab_mut(id) {
            tab.forget_view();
            tab.sync = super::sync::Syncing::default();
            tab.relocation.forget_waiting();
            tab.unlock.start_afresh();
            tab.notices
                .retain(|notice| super::shell::outlives_lock(notice.topic));
        }
    }

    /// The key and the content are gone: so has everything that comes from
    /// them.
    pub(super) fn locked(&mut self, id: TabId, occasion: Occasion) {
        // What was hidden has gone from the screen already. Whoever is typing
        // the password there meanwhile is not disturbed.
        if self.tab(id).is_some_and(|tab| tab.hidden_for.is_none()) {
            self.conceal(id);
        }
        if let Some(tab) = self.tab_mut(id) {
            tab.forget_content();
        }
        if occasion == Occasion::Close {
            self.remove_tab(id);
        } else {
            self.catch_up(id);
        }
    }

    /// Saving has failed while the user wanted to lock or to close.
    pub(super) fn cannot_leave(&mut self, id: TabId, occasion: Occasion, code: &'static str) {
        if is_lock(occasion) {
            // The page says what has happened, and the save is tried again.
            let now = self.now();
            if let Some(tab) = self.tab_mut(id) {
                tab.saving.note_failure(code, now);
            }
            return;
        }
        self.show_tab(id);
        let pending = Pending::about(Question::DiscardChanges, Subject::Tab(id));
        self.ask(pending.because(code));
    }

    /// Writes the changes into the data folder, because they cannot be saved
    /// and nobody is there who could decide.
    pub(super) fn rescue(&mut self, id: TabId) {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else {
            return;
        };
        if tab.saving.is_rescuing {
            return;
        }
        let Ok(job) = tab.session.rescue_job(&self.paths) else {
            return;
        };
        tab.saving.is_rescuing = true;
        self.jobs.run(
            move || job.run(),
            move |desk, result| match result {
                Some(Ok(rescued)) => desk.note_rescue(id, rescued),
                // The database stays open: a loss is worse than a late lock.
                // `retry_saves` tries both again.
                Some(Err(error)) => desk.rescue_failed(id, error.code()),
                None => desk.rescue_failed(id, problem::JOB_LOST),
            },
        );
    }

    fn rescue_failed(&mut self, id: TabId, code: &'static str) {
        let now = self.now();
        let Some(tab) = self.tab_mut(id) else { return };
        tab.saving.is_rescuing = false;
        tab.saving.note_failure(code, now);
        // The copy is the only place for these changes (KDBX-02), and somebody is there
        // who wants to close the database.
        let occasion = tab.leaving.filter(|occasion| !is_lock(*occasion));
        if let Some(occasion) = occasion.filter(|_| tab.session.conversion().is_some()) {
            self.cannot_leave(id, occasion, code);
        }
    }

    /// Remembers the rescued file before the database is locked. If that fails, it is
    /// locked all the same: the next start finds the file, see
    /// [`Desk::look_for_rescued`].
    fn note_rescue(&mut self, id: TabId, rescued: Rescued) {
        let Some(tab) = self.tab(id) else { return };
        let path = tab.session.path().to_owned();
        self.config.note_rescue(&path, &rescued);
        let job = self.store.save_job(&self.config);
        self.config_jobs += 1;
        self.jobs.run(
            move || job.run(),
            move |desk, result| {
                desk.config_saved(result);
                desk.lock_rescued(id, rescued);
            },
        );
    }

    fn lock_rescued(&mut self, id: TabId, rescued: Rescued) {
        let Some(tab) = self.tab_mut(id) else { return };
        if tab.is_being_revealed() {
            tab.held
                .push(Box::new(move |desk| desk.lock_rescued(id, rescued)));
            return;
        }
        tab.saving.is_rescuing = false;
        // The file must not be written (KDBX-02), so the changes have found their place.
        let is_kept = tab.session.note_rescued(&rescued)
            && tab.session.is_settled()
            && !tab.session.is_saved();
        if is_kept {
            tab.unsaved_since = None;
            tab.saving.succeeded();
        }
        match tab.leaving {
            Some(occasion) if is_kept && !is_lock(occasion) => return self.go_on_leaving(id),
            Some(_) if is_kept => {}
            Some(occasion) if !occasion.is_attended() => {}
            // Somebody has come back and can decide about the changes, or the database
            // stays open.
            _ => return,
        }
        let because = match tab.saving.failure() {
            _ if is_kept => Error::OldFormat.code(),
            failure => failure.unwrap_or_default(),
        };
        let because = because.to_owned();
        match tab.session.lock_rescued(&rescued) {
            Ok(()) => {
                self.locked(id, Occasion::AutoLock);
                if let Some(tab) = self.tab_mut(id) {
                    tab.unlock.show_rescued(rescued.path(), because);
                }
            }
            Err(error) => self.rescue_failed(id, error.code()),
        }
    }

    /// Takes a tab out of the row. Its database is locked.
    fn remove_tab(&mut self, id: TabId) {
        let Some(place) = self.tabs.iter().position(|tab| tab.id == id) else {
            return;
        };
        self.tabs.remove(place);
        if self.place == Place::Tab(id) {
            // The neighbour on the right, then the one on the left.
            let next = self.tabs.get(place).or_else(|| self.tabs.last());
            self.place = next.map_or(Place::Start, |tab| Place::Tab(tab.id));
        }
        if self.place_before == Place::Tab(id) {
            self.place_before = Place::Start;
        }
    }

    /// The user wants to end the program. Returns whether the window may
    /// close at once.
    pub(super) fn quit(&mut self) -> bool {
        if self.has_quit {
            return true;
        }
        // The open question first. It can be about what would be lost. Who does
        // not confirm the note before the first use can still leave.
        let is_first_note = |pending: &Pending| pending.question == Question::FirstNote;
        if !self.questions.iter().all(is_first_note) || self.asks_about_the_dialog() {
            return false;
        }
        self.is_quitting = true;
        self.quits_since = Some(self.now());
        for tab in &mut self.tabs {
            tab.at_the_end = None;
        }
        let open = self.tabs.iter().filter(|tab| !tab.is_locked());
        let open: Vec<TabId> = open.map(|tab| tab.id).collect();
        for id in open {
            // A question about one database can end in "back".
            if self.is_quitting {
                self.leave(id, Occasion::Quit);
            }
        }
        self.end_if_ready();
        self.has_quit && self.config_jobs == 0
    }

    /// Ends the program if every database is settled. Only now anything is
    /// locked or thrown away.
    pub(super) fn end_if_ready(&mut self) {
        if self.is_quitting && !self.has_quit {
            // A copy that the user has asked for is finished first.
            if self.exports > 0 {
                return;
            }
            // A locked database may still be sending what has not arrived yet.
            let has_time = self.quits_since.is_some_and(|since| {
                self.now().since(since) < keemesh_service::sync::LOCK_WAITS_AT_MOST
            });
            let is_sending = |tab: &super::Tab| tab.is_locked() && tab.session.is_syncing();
            if has_time && self.tabs.iter().any(is_sending) {
                return;
            }
            let is_settled = |tab: &super::Tab| tab.is_locked() || tab.at_the_end.is_some();
            if !self.tabs.iter().all(is_settled) {
                return;
            }
            // Nothing can be changed while the program ends. Should it happen
            // all the same, the database is settled once more.
            let has_changed = |tab: &super::Tab| {
                tab.at_the_end == Some(AtTheEnd::Lock) && !tab.session.is_settled()
            };
            if let Some(id) = self
                .tabs
                .iter()
                .find(|tab| has_changed(tab))
                .map(|tab| tab.id)
            {
                if let Some(tab) = self.tab_mut(id) {
                    tab.at_the_end = None;
                }
                self.leave(id, Occasion::Quit);
                return;
            }
            for tab in &mut self.tabs {
                if tab.at_the_end == Some(AtTheEnd::Discard) {
                    tab.session.discard();
                } else {
                    // Without changes this cannot fail.
                    let _ = tab.session.lock();
                }
                tab.forget_content();
                tab.unlock.cancel();
            }
            let _ = self.clipboard.clear();
            self.secrets.clear();
            self.close_dialogs_without_asking();
            self.has_quit = true;
            self.remember_window();
        }
        if self.has_quit && self.config_jobs == 0 {
            // Without an event loop there is nothing to end.
            let _ = slint::quit_event_loop();
        }
    }
}
