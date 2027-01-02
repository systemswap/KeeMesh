//! Questions to the user. One is open at a time, the others wait.

use keemesh_core::{
    edit,
    model::{Time, Uuid},
};
use slint::ComponentHandle;

use super::{Desk, Handle, connect, tab::TabId};
use crate::{
    generated::{Answer, MainWindow, Question, Questions},
    presenter::{
        date,
        shortened::{LINE, beginning},
    },
};

/// What a question is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Subject {
    /// A database as a whole.
    Tab(TabId),
    /// A group, an entry or an icon in it.
    Object(TabId, Uuid),
    /// A database in the list of the start page.
    Listed(std::path::PathBuf),
    /// The dialog that is open, or a setting.
    Program,
}

impl Subject {
    /// The database that has to be open for an answer to make sense.
    pub(super) fn tab(&self) -> Option<TabId> {
        match self {
            Self::Tab(id) | Self::Object(id, _) => Some(*id),
            Self::Listed(_) | Self::Program => None,
        }
    }
}

/// A question that waits for its answer.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Pending {
    pub(super) question: Question,
    pub(super) subject: Subject,
    /// A name for the text of the question. Empty: that of the database.
    name: String,
    count: usize,
    /// The code of the error that has led to the question.
    error: String,
    file: FileFacts,
}

/// What a question says about a file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct FileFacts {
    pub(super) path: String,
    /// The link that leads to the file.
    pub(super) link: String,
    pub(super) modified: Option<Time>,
    /// A copy with changes that could not be saved.
    pub(super) rescued: String,
}

impl Pending {
    pub(super) fn about(question: Question, subject: Subject) -> Self {
        Self {
            question,
            subject,
            name: String::new(),
            count: 0,
            error: String::new(),
            file: FileFacts::default(),
        }
    }

    pub(super) fn named(self, name: impl Into<String>) -> Self {
        Self {
            // It can come from the database.
            name: beginning(&name.into(), LINE).into_owned(),
            ..self
        }
    }

    pub(super) fn with_count(self, count: usize) -> Self {
        Self { count, ..self }
    }

    pub(super) fn with_file(self, file: FileFacts) -> Self {
        Self { file, ..self }
    }

    pub(super) fn because(self, code: &str) -> Self {
        Self {
            error: code.to_owned(),
            ..self
        }
    }
}

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<Questions>();
        on_answered => |desk, answer| desk.answered(answer);
    }
}

impl Desk {
    pub(super) fn ask(&mut self, pending: Pending) {
        let is_same = |other: &Pending| {
            (other.question, &other.subject) == (pending.question, &pending.subject)
        };
        if !self.questions.iter().any(is_same) {
            self.questions.push_back(pending);
        }
    }

    pub(super) fn is_asking_about(&self, id: TabId) -> bool {
        self.questions
            .iter()
            .any(|pending| pending.subject == Subject::Tab(id))
    }

    pub(super) fn answered(&mut self, answer: Answer) {
        let Some(pending) = self.questions.pop_front() else {
            return;
        };
        match (pending.question, pending.subject) {
            (Question::FirstNote, _) => match answer {
                Answer::Yes => {
                    self.config.knows_first_note = true;
                    self.save_config();
                }
                // There is no way around it.
                _ => self.ask(Pending::about(Question::FirstNote, Subject::Program)),
            },
            (Question::LeaveEditor, Subject::Tab(id)) => match answer {
                Answer::Yes => self.save_editor_and_leave(id),
                Answer::Other => self.drop_editor_and_leave(id),
                Answer::Back => self.stay(id),
            },
            (
                Question::UnsavedLock | Question::UnsavedClose | Question::UnsavedQuit,
                Subject::Tab(id),
            ) => match answer {
                Answer::Yes => self.save_and_leave(id),
                Answer::Other => self.discard(id),
                Answer::Back => self.stay(id),
            },
            (Question::RemoveDatabase, Subject::Listed(path)) if answer == Answer::Other => {
                self.ask_to_remove_file(path);
            }
            (
                Question::TrashFile | Question::TrashLinkedFile | Question::DeleteFileForGood,
                Subject::Listed(path),
            ) => match answer {
                Answer::Yes => self.delete_file(path),
                _ => self.doomed = None,
            },
            (Question::DiscardChanges, Subject::Tab(id)) => match answer {
                Answer::Yes => self.discard(id),
                _ => self.stay(id),
            },
            (Question::LeaveGroupForm, _) => match answer {
                Answer::Yes => self.save_group(),
                Answer::Other => self.close_dialogs_without_asking(),
                Answer::Back => {}
            },
            (Question::LeaveIconName, _) => match answer {
                Answer::Yes => self.save_icon_name(),
                Answer::Other => self.icon_naming = None,
                Answer::Back => {}
            },
            (
                question @ (Question::CreateCentralAgain
                | Question::ReplaceCentral
                | Question::OpenCostlyCentral
                | Question::ConvertCentral
                | Question::OverwriteCentral
                | Question::SyncWithOtherClock
                | Question::ForgetCentral),
                Subject::Tab(id),
            ) => self.answered_about_central(id, question, answer),
            (
                question @ (Question::FormerFile
                | Question::SharedFormerFile
                | Question::FormerFileAsCentral
                | Question::FormerFileOnlyAsCentral
                | Question::FormerFileForGood),
                Subject::Tab(id),
            ) => self.answered_about_former(id, question, answer),
            (Question::OtherName, Subject::Tab(id)) => self.answered_about_name(id, answer),
            (Question::ConvertDatabase, Subject::Tab(id)) => {
                self.answered_about_conversion(id, answer);
            }
            (_, _) if answer != Answer::Yes => {}
            (Question::RemoveIcons, _) => self.remove_icons(),
            (Question::ReplaceIcon, _) => self.replace_icon(),
            (Question::RemoveUnusedIcons, Subject::Tab(id)) => self.remove_unused_icons(id),
            (
                Question::DeleteEntryForGood | Question::DeleteGroupForGood,
                Subject::Object(id, object),
            ) => {
                let result = self.change(id, |database, now| {
                    edit::delete_permanently(database, object, now)
                });
                self.report(id, result);
            }
            (Question::EmptyRecycleBin, Subject::Tab(id)) => {
                let result = self.change(id, edit::empty_recycle_bin);
                self.report(id, result);
            }
            (Question::RemoveDatabase | Question::RemoveMissingDatabase, Subject::Listed(path)) => {
                self.remove_from_list(&path);
            }
            (Question::SetUpCentral, Subject::Tab(_)) => self.set_up_central(),
            (Question::NeverLock, _) => self.set_lock_after(None),
            // Every question is asked with the subject it needs.
            (question, subject) => debug_assert!(false, "{question:?} about {subject:?}"),
        }
    }

    pub(super) fn show_questions(&mut self, window: &MainWindow) {
        self.show_icon_removal(window);
        self.show_icon_replacement(window);
        let questions = window.global::<Questions>();
        let open = self.questions.front();
        let open = open.map(|pending| (pending.question, pending.subject.clone()));
        if self.shown.question != open {
            self.shown.question = open;
            self.shown.questions = self.shown.questions.wrapping_add(1);
        }
        let Some(pending) = self.questions.front() else {
            questions.set_open(Question::None);
            for clear in [
                Questions::set_name,
                Questions::set_time,
                Questions::set_path,
                Questions::set_link,
                Questions::set_rescued,
            ] {
                clear(&questions, "".into());
            }
            return;
        };
        let name = match &pending.subject {
            Subject::Tab(id) if pending.name.is_empty() => {
                self.tab(*id).map(|tab| tab.name.as_str())
            }
            _ => Some(pending.name.as_str()),
        };
        questions.set_name(name.unwrap_or_default().into());
        let tab = pending.subject.tab().and_then(|id| self.tab(id));
        let time = pending.file.modified;
        let time = time.or_else(|| tab.and_then(|tab| tab.unsaved_since));
        let time =
            time.map(|time| date::moment_text(time, self.date_form(), self.local_time.as_ref()));
        questions.set_time(time.unwrap_or_default().into());
        questions.set_path(pending.file.path.as_str().into());
        questions.set_link(pending.file.link.as_str().into());
        questions.set_rescued(pending.file.rescued.as_str().into());
        questions.set_count(super::convert::int(pending.count));
        questions.set_error(pending.error.as_str().into());
        questions.set_open(pending.question);
        questions.set_number(self.shown.questions);
    }
}
