//! The sync of a database with its targets, as far as the window has a part in
//! it: when one starts, its short visits, and what follows from its end (SYNC-01
//! to SYNC-08).
//!
//! What a sync does and what it leaves alone is decided in `keemesh-service`.
//! Nothing here answers a question for the user.

use std::{sync::Arc, time::SystemTime};

use keemesh_core::{
    kdbx::{Confirmed, Cost},
    model::Time,
};
use keemesh_platform::Moment;
use keemesh_service::{
    Occasion,
    sync::{
        Agreed, LOCK_WAITS_AT_MOST, NoRules, Schedule, Scope, SessionOwner, SyncDone, SyncRequest,
        SyncResult, TargetId, TargetState, Visit,
    },
};

use super::{Desk, central::Choice, tab::TabId};
use crate::{generated::Topic, jobs::Mailbox, presenter::problem};

/// The sync of one database. A lock begins it anew.
#[derive(Default)]
pub(super) struct Syncing {
    pub(super) schedule: Schedule,
    /// What the user has agreed to. It holds for one sync.
    pub(super) consent: Consent,
    /// The costs that the user has agreed to since the database was unlocked.
    pub(super) agreed_costs: Vec<Cost>,
    /// How the targets stood after the last sync since then.
    pub(super) states: Vec<(TargetId, TargetState)>,
    /// The code of the reason if the working copy could not be read or saved in
    /// it.
    pub(super) problem: Option<&'static str>,
    /// Since when the end waits for a last sync.
    pub(super) farewell: Option<Moment>,
    /// The central file that the user is choosing.
    pub(super) choice: Choice,
    /// The code of what the user was told that the sync asks. Empty: nothing.
    pub(super) told: String,
}

impl Syncing {
    /// Forgets how the targets stood, because they are other ones now.
    pub(super) fn forget_states(&mut self) {
        self.states.clear();
        self.problem = None;
        self.consent = Consent::default();
        self.agreed_costs.clear();
    }
}

/// Answers for the next sync.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Consent {
    pub(super) agreed: Agreed,
    /// The working copy of version 3 may become one of version 4 (KDBX-02).
    pub(super) may_convert: bool,
}

/// Brings the visits of a sync to the session in its tab.
struct Owner {
    mailbox: Mailbox<Desk>,
    tab: TabId,
}

impl SessionOwner for Owner {
    fn receive(&self, visit: Visit) {
        let tab = self.tab;
        self.mailbox.post(move |desk| desk.visited(tab, visit));
    }
}

impl Desk {
    fn has_target(&self, id: TabId) -> bool {
        let tab = self.tab(id);
        tab.is_some_and(|tab| !self.config.targets(tab.session.path()).is_empty())
    }

    /// The database was unlocked: what other devices have changed comes in
    /// (SYNC-01). The user can work meanwhile.
    pub(super) fn sync_after_opening(&mut self, id: TabId) {
        let now = self.now();
        if let Some(tab) = self.tab_mut(id) {
            tab.sync.schedule.triggered(now);
        }
        self.start_due_sync(id);
    }

    /// The user wants a sync now (SYNC-03). It saves first.
    pub(super) fn sync_by_hand(&mut self, id: TabId) {
        let now = self.now();
        if let Some(tab) = self.tab_mut(id) {
            tab.sync.schedule.requested(now);
        }
        self.start_due_sync(id);
    }

    /// The file has new changes. They go to the target a little later (SYNC-02),
    /// and until then the configuration knows that they are not there
    /// (SYNC-11).
    pub(super) fn note_save(&mut self, id: TabId) {
        if !self.has_target(id) {
            return;
        }
        let now = self.now();
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else {
            return;
        };
        self.config.note_saves(&tab.session, SystemTime::now());
        if tab.has_content() {
            tab.sync.schedule.saved(now);
        }
        self.save_config();
    }

    pub(super) fn start_due_syncs(&mut self) {
        for id in self.tabs.iter().map(|tab| tab.id).collect::<Vec<_>>() {
            self.start_due_sync(id);
        }
    }

    /// Starts the sync of a database if it is time for one.
    pub(super) fn start_due_sync(&mut self, id: TabId) {
        let now = self.now();
        if !self.has_target(id) {
            return;
        }
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else {
            return;
        };
        // An earlier one that was cancelled can still be on its way out.
        let is_ready = tab.has_content()
            && !tab.session.is_read_only()
            && !tab.session.is_syncing()
            && tab.relocation.moving.is_none()
            && tab.at_the_end.is_none();
        if !is_ready {
            return;
        }
        let Some(scope) = tab.sync.schedule.start(now, tab.session.is_saved()) else {
            return;
        };
        let mut targets = self.config.sync_targets(&tab.session);
        if let Scope::Only(wanted) = &scope {
            targets.retain(|target| wanted.contains(&target.id()));
        }
        let consent = std::mem::take(&mut tab.sync.consent);
        for target in &mut targets {
            let agreed = &mut target.agreed;
            agreed.create_again |= consent.agreed.create_again;
            agreed.replace_unreadable |= consent.agreed.replace_unreadable;
            agreed.other_clock |= consent.agreed.other_clock;
            agreed.conversion |= consent.agreed.conversion;
        }
        let request = SyncRequest {
            targets,
            // A folder needs no permission of the network.
            rules: Arc::new(NoRules),
            sign_ins: Arc::clone(&self.sign_ins),
            is_by_hand: tab.sync.schedule.is_by_hand(),
            confirmed: Confirmed::values(tab.sync.agreed_costs.clone()),
            may_convert: consent.may_convert,
        };
        let Ok(Some(job)) = tab.session.sync_job(request) else {
            tab.sync.schedule.ended(now, None);
            return;
        };
        let owner = Owner {
            mailbox: self.jobs.mailbox(),
            tab: id,
        };
        self.jobs.run(
            move || job.run(&owner),
            move |desk, done| desk.sync_ended(id, done),
        );
    }

    /// A sync does its short work with the database. What is being entered in an
    /// editor stays as it is.
    fn visited(&mut self, id: TabId, visit: Visit) {
        // Without the database the visit is dropped, which ends the sync.
        let Some(tab) = self.tab_mut(id) else { return };
        let is_changed = tab.session.receive(visit);
        if tab.session.is_saved() {
            tab.unsaved_since = None;
        } else if tab.unsaved_since.is_none() {
            tab.unsaved_since = Some(Time::now());
        }
        if is_changed {
            self.check_similar_names(id);
            self.refresh(id);
        }
    }

    fn sync_ended(&mut self, id: TabId, done: Option<SyncDone>) {
        let now = self.now();
        // Its tab was closed meanwhile.
        let Some(tab) = self.tab_mut(id) else { return };
        let Some(done) = done else {
            tab.session.sync_lost();
            tab.sync.schedule.ended(now, None);
            tab.sync.problem = Some(problem::JOB_LOST);
            self.go_on_relocating(id);
            self.go_on_leaving(id);
            return;
        };
        // The database was locked since then, and the schedule is a new one.
        let Some(result) = tab.session.synced(done) else {
            return;
        };
        tab.sync.schedule.ended(now, Some(&result));
        let has_file = result.problem.is_none();
        if has_file {
            // What another program has written is part of the database now.
            tab.notices
                .retain(|notice| notice.topic != Topic::ChangedOutside);
        }
        if tab.session.is_saved() && !tab.saving.is_running() {
            tab.unsaved_since = None;
            tab.saving.succeeded();
        }
        if let Some(report) = result.saved.clone() {
            self.report_save(id, report);
        }
        self.take_over_states(id, &result);
        // If the working copy could not be written, the changes take the way of
        // every other save, with its messages.
        self.save_if_due(id, Occasion::Change);
        self.go_on_relocating(id);
        self.go_on_leaving(id);
        self.start_due_sync(id);
    }

    /// Remembers how the targets stand, on the disk as well.
    fn take_over_states(&mut self, id: TabId, result: &SyncResult) {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else {
            return;
        };
        for target in &result.targets {
            tab.sync.states.retain(|(known, _)| *known != target.id);
            tab.sync.states.push((target.id, target.state.clone()));
        }
        tab.sync.problem = result.problem.as_ref().map(keemesh_service::Error::code);
        self.config
            .note_sync(&tab.session, result, SystemTime::now());
        self.tell_what_sync_asks(id);
        self.save_config();
    }

    /// Sends what has not arrived yet, after the database was locked (SYNC-07).
    /// This takes no key, so the lock never waits for it. If another device has
    /// changed the target meanwhile, the next unlocking brings both together.
    pub(super) fn catch_up(&mut self, id: TabId) {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else {
            return;
        };
        if !tab.is_locked() || !self.config.is_pending(&tab.session) {
            return;
        }
        let targets = self.config.sync_targets(&tab.session);
        let sign_ins = Arc::clone(&self.sign_ins);
        let job = tab
            .session
            .catch_up_job(targets, Arc::new(NoRules), sign_ins);
        let Some(job) = job else {
            return;
        };
        self.jobs.run(
            move || job.run(),
            move |desk, done| desk.caught_up(id, done),
        );
    }

    fn caught_up(&mut self, id: TabId, done: Option<SyncDone>) {
        let Some(tab) = self.tab_mut(id) else { return };
        match done {
            None => tab.session.sync_lost(),
            // Unless the database was unlocked meanwhile.
            Some(done) => {
                if let Some(result) = tab.session.synced(done) {
                    self.take_over_states(id, &result);
                }
            }
        }
        self.end_if_ready();
    }

    /// Whether closing waits for a last sync (SYNC-02). It is the only one, and
    /// it has [`LOCK_WAITS_AT_MOST`]: the changes are in the working copy, and the
    /// next opening brings them to the target.
    ///
    /// A lock does not wait, because the content has to be out of sight at once;
    /// [`Desk::catch_up`] follows it.
    pub(super) fn waits_for_last_sync(&mut self, id: TabId, occasion: Occasion) -> bool {
        if !matches!(occasion, Occasion::Close | Occasion::Quit) {
            return false;
        }
        let now = self.now();
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else {
            return false;
        };
        if let Some(since) = tab.sync.farewell {
            let is_over = now.since(since) >= LOCK_WAITS_AT_MOST;
            if is_over {
                tab.session.cancel_sync();
            }
            return tab.session.is_syncing() && !is_over;
        }
        if !self.config.is_pending(&tab.session) {
            return false;
        }
        tab.sync.farewell = Some(now);
        tab.sync.schedule.triggered(now);
        self.start_due_sync(id);
        self.tab(id).is_some_and(|tab| tab.session.is_syncing())
    }

    /// Goes on with closing where a last sync takes too long.
    pub(super) fn stop_waiting_for_syncs(&mut self, now: Moment) {
        let is_over = |tab: &&super::Tab| {
            let since = tab.sync.farewell;
            since.is_some_and(|since| now.since(since) >= LOCK_WAITS_AT_MOST)
        };
        let over: Vec<TabId> = self.tabs.iter().filter(is_over).map(|tab| tab.id).collect();
        for id in over {
            self.go_on_leaving(id);
        }
        self.end_if_ready();
    }
}
