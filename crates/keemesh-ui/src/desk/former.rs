//! The question what is to become of the file in which a database was before it
//! moved.
//!
//! The configuration names such a file until the user has decided about it. So the
//! question comes right after the database has moved, and again when it is opened
//! the next time, if it was locked or the program has ended without an answer. It
//! waits until the user is at the database and nothing else is open.

use keemesh_service::{
    Error, Former, FormerState, RemovableFile, Removed, WithoutTrash, sync::Expected,
};

use super::{
    Desk,
    dialogs::OpenDialog,
    questions::{FileFacts, Pending, Subject},
    relocate::shown,
    tab::TabId,
};
use crate::generated::{Answer, CompactMenu, Notice, Question, Topic};

/// What is being done about a former file. It is one at a time, because an answer
/// has to be about the file that the question has named.
#[derive(Default)]
pub(super) enum AboutFormer {
    #[default]
    Nothing,
    /// A job looks at the file, or deletes it.
    Working,
    /// The question is there.
    Asked(Former, Option<Box<Doomed>>),
}

/// The file, as far as it can be deleted with the next answer.
pub(super) enum Doomed {
    ToTrash(RemovableFile),
    ForGood(WithoutTrash),
}

impl Desk {
    /// Takes over which former files of a database are undecided. Called when it
    /// was opened and when it has moved.
    pub(super) fn remember_formers(&mut self, id: TabId) {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else {
            return;
        };
        if tab.has_content() {
            tab.relocation.formers = self.config.formers(tab.session.path()).into();
        }
    }

    /// Whether the user is at this database and has nothing else open.
    pub(super) fn has_nothing_else_open(&self, id: TabId) -> bool {
        let is_tab_free = self.tab(id).is_some_and(|tab| {
            tab.editor.is_none()
                && tab.leaving.is_none()
                && tab.relocation.moving.is_none()
                && tab.sync.choice.checking.is_none()
        });
        is_tab_free
            && self.usable_tab() == Some(id)
            && self.questions.is_empty()
            && matches!(self.open_dialog, OpenDialog::None)
            && self.path_request.is_none()
            && self.compact_menu == CompactMenu::None
    }

    /// Looks at the next former file of the database that is shown, as soon as the
    /// user can be asked about it. Called after everything that happens.
    pub(super) fn go_on_with_formers(&mut self) {
        let is_working = !matches!(self.former, AboutFormer::Nothing);
        let id = self.usable_tab().filter(|_| !is_working);
        let Some(id) = id.filter(|id| self.has_nothing_else_open(*id)) else {
            return;
        };
        let tab = self.tab_mut(id);
        let Some(former) = tab.and_then(|tab| tab.relocation.formers.pop_front()) else {
            return;
        };
        let job = former.look_job(&self.config);
        self.former = AboutFormer::Working;
        self.jobs.run(
            move || job.run(),
            move |desk, result| {
                desk.former = AboutFormer::Nothing;
                desk.looked_at_former(id, former, result);
            },
        );
    }

    fn looked_at_former(&mut self, id: TabId, former: Former, state: Option<FormerState>) {
        match state {
            Some(FormerState::Settled) => self.forget_former(&former),
            Some(FormerState::Changed) => self.former_was_changed(&former),
            Some(FormerState::Undecided { file, is_shared }) => {
                if self.has_nothing_else_open(id) {
                    self.ask_about_former(id, former, file, is_shared);
                } else if let Some(tab) = self.tab_mut(id)
                    && tab.has_content()
                {
                    // The user has opened something meanwhile. It is looked at again
                    // after that.
                    let formers = &mut tab.relocation.formers;
                    formers.retain(|other| other.path() != former.path());
                    formers.push_front(former);
                }
            }
            Some(FormerState::InUse) | None => self.former_stays(&former),
        }
    }

    fn ask_about_former(
        &mut self,
        id: TabId,
        former: Former,
        file: Option<RemovableFile>,
        is_shared: bool,
    ) {
        let has_central = !self.config.targets(former.new_path()).is_empty();
        let question = match (is_shared, has_central, &file) {
            (true, false, Some(_)) => Question::FormerFileAsCentral,
            (true, false, None) => Question::FormerFileOnlyAsCentral,
            (true, true, Some(_)) => Question::SharedFormerFile,
            (false, _, Some(_)) => Question::FormerFile,
            (_, _, None) => return self.former_stays(&former),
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
        self.former = AboutFormer::Asked(former, file.map(Box::new));
        self.ask(Pending::about(question, Subject::Tab(id)).with_file(facts));
    }

    /// The user has decided about the former file.
    pub(super) fn answered_about_former(&mut self, id: TabId, question: Question, answer: Answer) {
        let AboutFormer::Asked(former, file) = std::mem::take(&mut self.former) else {
            return;
        };
        let is_for_central = matches!(
            question,
            Question::FormerFileAsCentral | Question::FormerFileOnlyAsCentral
        );
        match (answer, file.map(|file| *file)) {
            (Answer::Yes, _) if is_for_central => {
                // The page says how it goes on. As a target, the file is a former
                // one no longer; if it cannot become one, it is still undecided.
                self.open_database_settings();
                self.choose_central(id, former.path().to_owned(), Expected::Database);
            }
            (Answer::Yes | Answer::Other, Some(Doomed::ToTrash(file))) => {
                self.trash_former(id, former, file);
            }
            (Answer::Yes | Answer::Other, Some(Doomed::ForGood(file))) => {
                self.delete_former(former, file);
            }
            (Answer::Back, _) | (_, None) => self.forget_former(&former),
        }
    }

    fn trash_former(&mut self, id: TabId, former: Former, file: RemovableFile) {
        let trash = std::sync::Arc::clone(&self.trash);
        let job = former.trash_job(file);
        self.former = AboutFormer::Working;
        self.jobs.run(
            move || job?.run(trash.as_ref()),
            move |desk, result| {
                desk.former = AboutFormer::Nothing;
                match result {
                    Some(Ok(Removed::InTrash)) => desk.forget_former(&former),
                    Some(Ok(Removed::WithoutTrash(file))) => {
                        // Of a database that is locked meanwhile, nobody is asked. It
                        // stays undecided.
                        if desk.tab(id).is_some_and(|tab| tab.has_content()) {
                            let question = Question::FormerFileForGood;
                            let file = Some(Doomed::ForGood(file));
                            desk.ask_with_former(id, question, former, file);
                        }
                    }
                    Some(Err(error)) => desk.former_not_deleted(&former, &error),
                    None => desk.former_stays(&former),
                }
            },
        );
    }

    fn delete_former(&mut self, former: Former, file: WithoutTrash) {
        let job = former.delete_job(file);
        self.former = AboutFormer::Working;
        self.jobs.run(
            move || job?.run(),
            move |desk, result| {
                desk.former = AboutFormer::Nothing;
                match result {
                    Some(Ok(())) => desk.forget_former(&former),
                    Some(Err(error)) => desk.former_not_deleted(&former, &error),
                    None => desk.former_stays(&former),
                }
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
    /// database. The user has to know it, once.
    fn former_was_changed(&mut self, former: &Former) {
        self.tell_about(former, Topic::FormerFileChanged);
    }

    /// There is nothing to decide, or it could not be done. The file is still
    /// there, and the user is told so, once.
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
        self.forget_former(former);
    }

    /// Nobody is asked about this file again.
    fn forget_former(&mut self, former: &Former) {
        self.config.forget_former(former);
        self.save_config();
    }

    /// The question about a former file has gone without an answer, because the
    /// database was locked or closed. It comes again when it is opened.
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
        if matches!(self.former, AboutFormer::Asked(..)) && !self.questions.iter().any(is_about_it)
        {
            self.former = AboutFormer::Nothing;
        }
    }
}
