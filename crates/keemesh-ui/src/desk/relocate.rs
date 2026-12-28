//! Moving the file of an open database to another place, and the question what is
//! to become of the former file.
//!
//! The service copies the file and proves the copy. The order of everything else
//! is kept here: nothing is saved or synced until the configuration with the new
//! place is on the disk, and only then somebody is asked about the former file.

use std::path::{Path, PathBuf};

use keemesh_service::{
    Error, Former, Occasion, Relocated, RemovableFile, Removal, Removed, WithoutTrash,
    config::Registered, free_name, sync::Expected,
};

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
    }
}

/// The former file of a database that has moved, until the user has decided
/// about it.
pub(super) struct Asked {
    former: Former,
    file: Option<Doomed>,
}

enum Doomed {
    ToTrash(RemovableFile),
    ForGood(WithoutTrash),
}

fn shown(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

impl Desk {
    /// The user has chosen a new place for the file of a database.
    pub(super) fn relocate(&mut self, id: TabId, mut to: PathBuf) {
        if to.extension().is_none() {
            to.set_extension("kdbx");
        }
        let Some(tab) = self.tab_mut(id).filter(|tab| tab.has_content()) else {
            return;
        };
        if tab.relocation.moving.is_some() || tab.session.path() == to {
            return;
        }
        tab.relocation = Relocation {
            moving: Some(Moving::Waiting(to)),
            ..Relocation::default()
        };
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
        self.move_in_config(id, former.path(), former.new_path());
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

    fn move_in_config(&mut self, id: TabId, from: &Path, to: &Path) {
        self.config.relocate(from, to);
        let is_it = |known: &&Registered| known.path == to;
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
            let (from, to) = (former.path().to_owned(), former.new_path().to_owned());
            // Without a tab, no session has the new file.
            let is_back = self
                .tab_mut(id)
                .is_none_or(|tab| tab.session.back_to(&former));
            if is_back {
                self.move_in_config(id, &to, &from);
                self.save_config();
                let notice = Notice {
                    topic: Topic::NotMoved,
                    first: shown(&from).as_str().into(),
                    second: shown(&to).as_str().into(),
                    ..Notice::default()
                };
                self.notify(None, notice);
            }
            self.relocation_ended(id);
            return;
        }
        self.look_at_former(id, former);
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

    /// Looks at the former file before the user is asked about it.
    fn look_at_former(&mut self, id: TabId, former: Former) {
        let job = former.removal_job();
        self.jobs.run(
            move || job.run(),
            move |desk, result| match result {
                Some(Ok(Removal::File(file))) => desk.ask_about_former(id, former, Some(file)),
                Some(Err(Error::Changed)) => desk.former_was_changed(&former),
                // Nothing is left to decide about.
                Some(Err(Error::Read(std::io::ErrorKind::NotFound))) => {}
                // A link, or a file that is protected: it is not to be deleted.
                _ => desk.ask_about_former(id, former, None),
            },
        );
    }

    fn ask_about_former(&mut self, id: TabId, former: Former, file: Option<RemovableFile>) {
        let tab = self.tab(id);
        let tab = tab.filter(|tab| tab.has_content() && tab.leaving.is_none());
        let has_central = !self.config.targets(former.new_path()).is_empty();
        let question = match (former.is_shared(), has_central, &file) {
            _ if tab.is_none() => None,
            (true, false, Some(_)) => Some(Question::FormerFileAsCentral),
            (true, false, None) => Some(Question::FormerFileOnlyAsCentral),
            (true, true, Some(_)) => Some(Question::SharedFormerFile),
            (false, _, Some(_)) => Some(Question::FormerFile),
            (_, _, None) => None,
        };
        let Some(question) = question else {
            return self.former_stays(&former);
        };
        self.ask_with_former(id, question, former, file.map(Doomed::ToTrash));
    }

    fn ask_with_former(
        &mut self,
        id: TabId,
        question: Question,
        former: Former,
        file: Option<Doomed>,
    ) {
        let facts = FileFacts {
            path: shown(former.path()),
            // Where the database is now.
            link: shown(former.new_path()),
            ..FileFacts::default()
        };
        // Another database can have moved meanwhile. Its former file stays.
        if let Some(earlier) = self.former.replace(Asked { former, file }) {
            self.former_stays(&earlier.former);
        }
        self.ask(Pending::about(question, Subject::Tab(id)).with_file(facts));
    }

    /// The user has decided about the former file, or about another name.
    pub(super) fn answered_about_place(&mut self, id: TabId, question: Question, answer: Answer) {
        if question == Question::OtherName {
            let tab = self.tab_mut(id);
            let other_name = tab.and_then(|tab| tab.relocation.other_name.take());
            if let Some(to) = other_name.filter(|_| answer == Answer::Yes) {
                self.relocate(id, to);
            }
            return;
        }
        let Some(Asked { former, file }) = self.former.take() else {
            return;
        };
        let is_for_central = matches!(
            question,
            Question::FormerFileAsCentral | Question::FormerFileOnlyAsCentral
        );
        match answer {
            Answer::Back => {}
            Answer::Yes if is_for_central => {
                self.choose_central(id, former.path().to_owned(), Expected::Database);
            }
            Answer::Yes | Answer::Other => match file {
                Some(Doomed::ToTrash(file)) => self.trash_former(id, former, file),
                Some(Doomed::ForGood(file)) => self.delete_former(former, file),
                None => {}
            },
        }
    }

    fn trash_former(&mut self, id: TabId, former: Former, file: RemovableFile) {
        let trash = std::sync::Arc::clone(&self.trash);
        let job = former.trash_job(file);
        self.jobs.run(
            move || job?.run(trash.as_ref()),
            move |desk, result| match result {
                Some(Ok(Removed::InTrash)) => {}
                Some(Ok(Removed::WithoutTrash(file))) => {
                    if desk.tab(id).is_none_or(|tab| !tab.has_content()) {
                        return desk.former_stays(&former);
                    }
                    let question = Question::FormerFileForGood;
                    desk.ask_with_former(id, question, former, Some(Doomed::ForGood(file)));
                }
                Some(Err(error)) => desk.former_not_deleted(&former, &error),
                None => desk.former_stays(&former),
            },
        );
    }

    fn delete_former(&mut self, former: Former, file: WithoutTrash) {
        let job = former.delete_job(file);
        self.jobs.run(
            move || job?.run(),
            move |desk, result| match result {
                Some(Ok(())) => {}
                Some(Err(error)) => desk.former_not_deleted(&former, &error),
                None => desk.former_stays(&former),
            },
        );
    }

    fn former_not_deleted(&mut self, former: &Former, error: &Error) {
        if *error == Error::Changed {
            self.former_was_changed(former);
        } else {
            self.former_stays(former);
        }
    }

    /// What another program has written there since the copy is not in the
    /// database. The user has to know it.
    fn former_was_changed(&mut self, former: &Former) {
        self.tell_about(former, Topic::FormerFileChanged);
    }

    /// Nobody could decide about the former file, so it is still there.
    fn former_stays(&mut self, former: &Former) {
        self.tell_about(former, Topic::FormerFileStays);
    }

    fn tell_about(&mut self, former: &Former, topic: Topic) {
        let notice = Notice {
            topic,
            first: shown(former.path()).as_str().into(),
            second: shown(former.new_path()).as_str().into(),
            ..Notice::default()
        };
        self.notify(None, notice);
    }

    /// The question about a former file has gone without an answer.
    pub(super) fn give_up_former(&mut self) {
        let is_about_it = |pending: &Pending| {
            matches!(
                pending.question,
                Question::FormerFile
                    | Question::SharedFormerFile
                    | Question::FormerFileAsCentral
                    | Question::FormerFileOnlyAsCentral
                    | Question::FormerFileForGood
            )
        };
        if !self.questions.iter().any(is_about_it)
            && let Some(asked) = self.former.take()
        {
            self.former_stays(&asked.former);
        }
    }
}
