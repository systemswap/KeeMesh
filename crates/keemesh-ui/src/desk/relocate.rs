//! Moving the file of an open database to another place.
//!
//! The service copies the file and proves the copy. The order of everything else
//! is kept here: nothing is saved or synced until the configuration with the new
//! place is on the disk, and only then somebody is asked about the former file,
//! see [`super::former`].

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
};

use keemesh_service::{Error, Former, Occasion, Relocated, config::Registered, free_name};

use super::{
    Desk,
    questions::{FileFacts, Pending, Subject},
    tab::TabId,
};
use crate::{
    generated::{Answer, Notice, Question, Topic},
    presenter::problem,
};

/// How far a database is on its way to another place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Moving {
    /// The present file gets every change first, and a sync ends.
    Waiting(PathBuf),
    /// The file is being copied, or the configuration written.
    Working,
}

/// What the user was told about moving the file.
#[derive(Debug, Default)]
pub(super) struct Relocation {
    pub(super) moving: Option<Moving>,
    /// The code of the error why the last place could not be used.
    pub(super) problem: String,
    /// A free name, because there is a file with the one that was chosen.
    other_name: Option<PathBuf>,
    /// The former files about which the user is still to be asked, one after the
    /// other. Each of them comes once while the database is open.
    pub(super) formers: VecDeque<Former>,
}

impl Relocation {
    /// The content is gone, so nothing can be copied any more. A job that runs
    /// already reports its end later.
    pub(super) fn forget_waiting(&mut self) {
        if !matches!(self.moving, Some(Moving::Working)) {
            self.moving = None;
        }
        self.problem.clear();
        self.other_name = None;
        // They are noted in the configuration, for the next time it is opened.
        self.formers.clear();
    }
}

pub(super) fn shown(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

impl Desk {
    /// The user has chosen a new place for the file of a database.
    pub(super) fn relocate(&mut self, id: TabId, to: PathBuf) {
        let Some(tab) = self.tab_mut(id).filter(|tab| tab.has_content()) else {
            return;
        };
        if tab.relocation.moving.is_some() || tab.session.path() == to {
            return;
        }
        tab.relocation.moving = Some(Moving::Waiting(to));
        tab.relocation.problem.clear();
        tab.relocation.other_name = None;
        // What it has not sent yet goes from the new place.
        tab.session.cancel_sync();
        self.save(id);
        self.go_on_relocating(id);
    }

    /// Copies the file as soon as it has every change and nobody else works with
    /// it. Called whenever a save or a sync has ended.
    pub(super) fn go_on_relocating(&mut self, id: TabId) {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else {
            return;
        };
        let Some(Moving::Waiting(to)) = &tab.relocation.moving else {
            return;
        };
        if tab.saving.is_running() || tab.session.is_syncing() {
            return;
        }
        if let Some(code) = tab.saving.failure() {
            // The message above the page says it as well, with what can be done.
            tab.relocation.problem = code.to_owned();
            tab.relocation.moving = None;
            return;
        }
        if tab.session.conversion().is_some() && !tab.session.is_saved() {
            // The file has to get the changes first, and it must not be written (KDBX-02).
            Error::OldFormat
                .code()
                .clone_into(&mut tab.relocation.problem);
            tab.relocation.moving = None;
            return;
        }
        let to = to.clone();
        match tab.session.relocate_job(to.clone(), &self.config) {
            Ok(Some(job)) => {
                tab.relocation.moving = Some(Moving::Working);
                tab.saving.hold();
                self.exports += 1;
                let paths = self.paths.clone();
                self.jobs.run(
                    move || {
                        job.run_in(&paths).map_err(|error| {
                            let is_taken = error.code() == problem::PATH_EXISTS;
                            (error, is_taken.then(|| free_name(&to)))
                        })
                    },
                    move |desk, result| desk.copied_to_new_place(id, result),
                );
            }
            Ok(None) => {}
            Err(Error::NotSaved) => self.save(id),
            Err(error) => {
                error.code().clone_into(&mut tab.relocation.problem);
                tab.relocation.moving = None;
            }
        }
    }

    fn copied_to_new_place(
        &mut self,
        id: TabId,
        result: Option<Result<Relocated, (Error, Option<PathBuf>)>>,
    ) {
        self.exports = self.exports.saturating_sub(1);
        let (code, other_name) = match result {
            Some(Ok(done)) => return self.go_on_at_new_place(id, done),
            Some(Err((error, other_name))) => (error.code(), other_name),
            None => (problem::JOB_LOST, None),
        };
        if let Some(tab) = self.tab_mut(id)
            && tab.has_content()
        {
            if other_name.is_none() {
                code.clone_into(&mut tab.relocation.problem);
            }
            if let Some(other_name) = other_name {
                let file = FileFacts {
                    path: shown(&other_name),
                    ..FileFacts::default()
                };
                tab.relocation.other_name = Some(other_name);
                let pending = Pending::about(Question::OtherName, Subject::Tab(id));
                self.ask(pending.with_file(file));
            }
        }
        self.relocation_ended(id);
    }

    /// The copy is proven. The session goes on with it, and the configuration is
    /// written before anything else happens.
    fn go_on_at_new_place(&mut self, id: TabId, done: Relocated) {
        let tab = self.tabs.iter_mut().find(|tab| tab.id == id);
        // Whoever is just closing the database does not want to wait for more.
        let tab = tab.filter(|tab| tab.leaving.is_none() && tab.at_the_end.is_none());
        let result = match tab {
            Some(tab) => tab.session.relocated(done).map_err(|done| *done),
            None => Err(done),
        };
        let former = match result {
            Ok(former) => former,
            Err(done) => {
                self.exports += 1;
                self.jobs.run(
                    move || done.undo(),
                    move |desk, _| {
                        desk.exports = desk.exports.saturating_sub(1);
                        desk.relocation_ended(id);
                        desk.end_if_ready();
                    },
                );
                return;
            }
        };
        self.config.relocated(&former);
        self.follow_name(id, former.new_path());
        let job = self.store.save_job(&self.config);
        self.config_jobs += 1;
        self.jobs.run(
            move || job.run(),
            move |desk, result| {
                let is_written = matches!(result, Some(Ok(())));
                desk.config_saved(result);
                desk.new_place_noted(id, former, is_written);
            },
        );
    }

    /// The name in the list can have followed the file.
    fn follow_name(&mut self, id: TabId, path: &Path) {
        let is_it = |known: &&Registered| known.path == path;
        let name = self.config.databases.iter().find(is_it);
        if let Some(name) = name.map(|known| known.name.clone())
            && let Some(tab) = self.tab_mut(id)
        {
            tab.name = name;
        }
    }

    /// The configuration is on the disk, or it could not be written. The next
    /// start of the program would open the former file then, so it stays the one
    /// that is used.
    fn new_place_noted(&mut self, id: TabId, former: Former, is_written: bool) {
        if !is_written {
            // Without a tab, no session has the new file.
            let is_back = self
                .tab_mut(id)
                .is_none_or(|tab| tab.session.back_to(&former));
            if is_back {
                self.config.back_to(&former);
                self.follow_name(id, former.path());
                self.save_config();
                let notice = Notice {
                    topic: Topic::NotMoved,
                    first: shown(former.path()).as_str().into(),
                    second: shown(former.new_path()).as_str().into(),
                    ..Notice::default()
                };
                self.notify(None, notice);
            }
            self.relocation_ended(id);
            return;
        }
        self.remember_formers(id);
        self.point_out_file_name(id);
        self.relocation_ended(id);
    }

    /// Saves and syncs go on.
    fn relocation_ended(&mut self, id: TabId) {
        let now = self.now();
        let Some(tab) = self.tab_mut(id) else { return };
        tab.relocation.moving = None;
        // The sync that had to end was perhaps not ready.
        tab.sync.schedule.triggered(now);
        if tab.saving.release() && !tab.session.is_saved() {
            self.save(id);
            return;
        }
        self.save_if_due(id, Occasion::Change);
        self.go_on_leaving(id);
        self.start_due_sync(id);
    }

    /// The user has decided about another name.
    pub(super) fn answered_about_name(&mut self, id: TabId, answer: Answer) {
        let tab = self.tab_mut(id);
        let other_name = tab.and_then(|tab| tab.relocation.other_name.take());
        if let Some(to) = other_name.filter(|_| answer == Answer::Yes) {
            self.relocate(id, to);
        }
    }
}
