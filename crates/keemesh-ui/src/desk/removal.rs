//! Deleting the file of a database that the user takes out of the list
//! (DB-10).
//!
//! The service leads through the steps. Here are the questions between them:
//! no file goes to the trash or away without one that names it.

use std::{
    path::{Path, PathBuf},
    time::SystemTime,
};

use keemesh_core::model::Time;
use keemesh_service::{Error, LinkedFile, RemovableFile, Removal, Removed, Session, WithoutTrash};

use super::{
    Desk, Place,
    questions::{FileFacts, Pending, Subject},
};
use crate::{
    generated::{Notice, Question, Topic},
    presenter::problem,
};

/// A file that is deleted if the user says yes.
pub(super) enum Doomed {
    ToTrash(RemovableFile),
    BehindLink(LinkedFile),
    ForGood(WithoutTrash),
}

fn shown(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn time_of(time: SystemTime) -> Option<Time> {
    let since_1970 = time.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    Time::from_unix(i64::try_from(since_1970.as_secs()).ok()?)
}

/// Whether a database is open. It can have another name in its tab than in the
/// list, if one of them is a link.
fn is_one_of(open: &[PathBuf], path: &Path) -> bool {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let path = real(path);
    open.iter().any(|open| real(open) == path)
}

impl Desk {
    /// The files of the databases that are open or are just being opened.
    fn files_in_use(&self) -> impl Iterator<Item = &Path> {
        let is_in_use = |tab: &&super::Tab| !tab.is_locked() || tab.unlock.is_running();
        let tabs = self.tabs.iter().filter(is_in_use);
        tabs.map(|tab| tab.session.path())
    }

    /// Looks at the file before the user is asked about it.
    pub(super) fn ask_to_remove_file(&mut self, path: PathBuf) {
        let open: Vec<_> = self.files_in_use().map(Path::to_owned).collect();
        let listed = path.clone();
        self.jobs.run(
            move || {
                if is_one_of(&open, &path) {
                    return Ok(None);
                }
                Session::new(path).removal_job()?.run().map(Some)
            },
            move |desk, result| match result {
                Some(Ok(Some(removal))) => desk.ask_about_file(listed, removal),
                Some(Ok(None)) => desk.file_not_deleted(&listed, problem::STILL_OPEN),
                Some(Err(Error::Read(std::io::ErrorKind::NotFound))) => desk.file_is_gone(&listed),
                Some(Err(error)) => desk.file_not_deleted(&listed, error.code()),
                None => desk.file_not_deleted(&listed, problem::JOB_LOST),
            },
        );
    }

    fn ask_about_file(&mut self, listed: PathBuf, removal: Removal) {
        let (question, facts, doomed) = match removal {
            Removal::File(file) => {
                let facts = FileFacts {
                    path: shown(file.path()),
                    modified: file.modified().and_then(time_of),
                    ..FileFacts::default()
                };
                (Question::TrashFile, facts, Doomed::ToTrash(file))
            }
            Removal::BehindLink(file) => {
                let facts = FileFacts {
                    path: shown(file.path()),
                    link: shown(file.link()),
                    ..FileFacts::default()
                };
                (Question::TrashLinkedFile, facts, Doomed::BehindLink(file))
            }
        };
        self.ask_to_delete(question, listed, facts, doomed);
    }

    fn ask_to_delete(
        &mut self,
        question: Question,
        listed: PathBuf,
        facts: FileFacts,
        doomed: Doomed,
    ) {
        let known = self.config.databases.iter().find(|one| one.path == listed);
        // Whoever has removed it from the list meanwhile wants to keep the file.
        let Some(name) = known.map(|known| known.name.clone()) else {
            return;
        };
        self.doomed = Some(doomed);
        let pending = Pending::about(question, Subject::Listed(listed));
        self.ask(pending.named(name).with_file(facts));
    }

    /// The user has said yes to the open question.
    pub(super) fn delete_file(&mut self, listed: PathBuf) {
        let Some(doomed) = self.doomed.take() else {
            return;
        };
        if self.files_in_use().any(|path| path == listed) {
            self.file_not_deleted(&listed, problem::STILL_OPEN);
            return;
        }
        let mut session = Session::new(listed.clone());
        let file = match doomed {
            Doomed::ToTrash(file) => file,
            Doomed::BehindLink(file) => file.follow(),
            Doomed::ForGood(file) => {
                self.jobs.run(
                    move || session.delete_job(file)?.run(),
                    move |desk, result| match result {
                        Some(Ok(())) => desk.file_deleted(&listed),
                        Some(Err(error)) => desk.file_not_deleted(&listed, error.code()),
                        None => desk.file_not_deleted(&listed, problem::JOB_LOST),
                    },
                );
                return;
            }
        };
        let trash = std::sync::Arc::clone(&self.trash);
        self.jobs.run(
            move || session.trash_job(file)?.run(trash.as_ref()),
            move |desk, result| match result {
                Some(Ok(Removed::InTrash)) => desk.file_deleted(&listed),
                Some(Ok(Removed::WithoutTrash(file))) => {
                    let facts = FileFacts {
                        path: shown(file.path()),
                        ..FileFacts::default()
                    };
                    let question = Question::DeleteFileForGood;
                    desk.ask_to_delete(question, listed, facts, Doomed::ForGood(file));
                }
                Some(Err(error)) => desk.file_not_deleted(&listed, error.code()),
                None => desk.file_not_deleted(&listed, problem::JOB_LOST),
            },
        );
    }

    fn file_deleted(&mut self, listed: &Path) {
        self.remove_from_list(listed);
        // A tab that only waits for a password has no use any more.
        let is_left = |tab: &&super::Tab| tab.is_locked() && tab.session.path() == listed;
        if let Some(id) = self.tabs.iter().find(is_left).map(|tab| tab.id) {
            let place = self.place;
            self.leave(id, keemesh_service::Occasion::Close);
            if place != Place::Tab(id) {
                self.place = place;
            }
        }
    }

    /// Nothing is left that could be deleted.
    fn file_is_gone(&mut self, listed: &Path) {
        self.file_deleted(listed);
        let notice = Notice {
            topic: Topic::FileGone,
            first: shown(listed).as_str().into(),
            ..Notice::default()
        };
        self.notify(None, notice);
    }

    fn file_not_deleted(&mut self, listed: &Path, code: &str) {
        let notice = Notice {
            topic: Topic::FileNotDeleted,
            error: code.into(),
            first: shown(listed).as_str().into(),
            ..Notice::default()
        };
        self.notify(None, notice);
    }
}
