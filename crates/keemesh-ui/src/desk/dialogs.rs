//! The dialogs above the page. One is open at a time; only the one for the name
//! of an icon can lie above another one.

use slint::ComponentHandle;

use super::{
    Desk,
    generator::GeneratorDialog,
    groups::GroupDialog,
    icon_name::IconNameDialog,
    load::LoadDialog,
    questions::{Pending, Subject},
    setup_dialog::SetupDialog,
    tab::TabId,
    target::TargetDialog,
    typed_path::PathRequest,
};
use crate::generated::{Dialog, MainWindow, Question, Shell};

/// The dialog that is open, with what has been entered in it.
#[derive(Default)]
pub(super) enum OpenDialog {
    #[default]
    None,
    About,
    Support,
    Generator(GeneratorDialog),
    Group(Box<GroupDialog>),
    LoadCentral(LoadDialog),
    CentralSetup(Box<SetupDialog>),
    Target(TargetDialog),
}

impl OpenDialog {
    /// The database that the dialog works for, if there is one.
    fn tab(&self) -> Option<TabId> {
        match self {
            Self::None | Self::About | Self::Support | Self::LoadCentral(_) => None,
            Self::CentralSetup(dialog) => dialog.tab(),
            Self::Generator(dialog) => dialog.tab(),
            Self::Group(dialog) => Some(dialog.tab),
            Self::Target(dialog) => Some(dialog.tab),
        }
    }
}

impl Desk {
    /// Closes the dialog, unless something in it would be lost.
    pub(super) fn close_dialog(&mut self) {
        if !self.asks_about_the_dialog() {
            self.open_dialog = OpenDialog::None;
        }
    }

    /// Asks if the dialog holds something that is not saved. Returns whether
    /// it does.
    pub(super) fn asks_about_the_dialog(&mut self) -> bool {
        let question = self.question_about_the_dialog();
        if let Some(question) = question {
            self.ask(Pending::about(question, Subject::Program));
        }
        question.is_some()
    }

    /// The question before the dialog is closed, if it holds something that is
    /// not saved.
    fn question_about_the_dialog(&self) -> Option<Question> {
        let naming = self.icon_naming.as_ref();
        if naming.is_some_and(IconNameDialog::is_changed) {
            return Some(Question::LeaveIconName);
        }
        match &self.open_dialog {
            OpenDialog::Group(dialog) if dialog.is_changed() => Some(Question::LeaveGroupForm),
            _ => None,
        }
    }

    /// Saves what is in the dialog if that is possible without a question.
    /// For the lock (SEC-03).
    pub(super) fn save_dialog_without_asking(&mut self) {
        // The name first: it can belong to the form.
        self.save_icon_name();
        if let OpenDialog::Group(dialog) = &self.open_dialog
            && dialog.form.is_changed()
        {
            self.save_group_at_once();
        }
    }

    /// Closes the dialog at once. What it holds is gone.
    pub(super) fn close_dialogs_without_asking(&mut self) {
        self.open_dialog = OpenDialog::None;
        self.icon_naming = None;
        self.questions.retain(|pending| {
            !matches!(
                pending.question,
                Question::LeaveGroupForm | Question::LeaveIconName
            )
        });
    }

    /// Closes what is open for a database that is locked now. A database can be
    /// locked while the user works with another one: what is open for that one
    /// stays.
    pub(super) fn close_dialogs_of(&mut self, id: TabId) {
        if self.open_dialog.tab() == Some(id) {
            self.close_dialogs_without_asking();
        }
        if self
            .icon_naming
            .as_ref()
            .is_some_and(|naming| naming.tab == id)
        {
            self.icon_naming = None;
        }
        if self.path_request.as_ref().and_then(PathRequest::tab) == Some(id) {
            self.path_request = None;
        }
        self.questions
            .retain(|pending| pending.subject.tab() != Some(id));
    }

    pub(super) fn show_dialogs(&mut self, window: &MainWindow) {
        let dialog = match &self.open_dialog {
            OpenDialog::None => Dialog::None,
            OpenDialog::About => Dialog::About,
            OpenDialog::Support => Dialog::Support,
            OpenDialog::Generator(_) => Dialog::Generator,
            OpenDialog::Group(_) => Dialog::Group,
            OpenDialog::LoadCentral(_) => Dialog::LoadCentral,
            OpenDialog::CentralSetup(_) => Dialog::CentralSetup,
            OpenDialog::Target(_) => Dialog::TargetGroup,
        };
        let shell = window.global::<Shell>();
        let before = shell.get_dialog();
        if before != dialog {
            // A closed dialog keeps nothing that was in it.
            match before {
                Dialog::Generator => self.clear_generator(window),
                Dialog::Group => self.clear_group(window),
                Dialog::LoadCentral => self.clear_load_dialog(window),
                Dialog::CentralSetup => self.clear_central_setup(window),
                Dialog::TargetGroup => self.clear_target(window),
                Dialog::None | Dialog::About | Dialog::Support => {}
            }
        }
        match dialog {
            Dialog::Generator => self.show_generator(window),
            Dialog::Group => self.show_group(window),
            Dialog::LoadCentral => self.show_load_dialog(window),
            Dialog::CentralSetup => self.show_central_setup(window),
            Dialog::TargetGroup => self.show_target(window),
            Dialog::None | Dialog::About | Dialog::Support => {}
        }
        shell.set_dialog(dialog);
        self.show_icon_name(window);
        self.show_path_request(window);
    }
}
