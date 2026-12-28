//! The dialogs above the page. One is open at a time.

use slint::ComponentHandle;

use super::{
    Desk,
    files::PathRequest,
    generator::GeneratorDialog,
    groups::GroupDialog,
    questions::{Pending, Subject},
    tab::TabId,
    target::TargetDialog,
};
use crate::generated::{Dialog, MainWindow, Question, Shell};

/// The dialog that is open, with what has been entered in it.
#[derive(Default)]
pub(super) enum OpenDialog {
    #[default]
    None,
    About,
    Generator(GeneratorDialog),
    Group(GroupDialog),
    Target(TargetDialog),
}

impl OpenDialog {
    /// The database that the dialog works for, if there is one.
    fn tab(&self) -> Option<TabId> {
        match self {
            Self::None | Self::About => None,
            Self::Generator(dialog) => dialog.for_editor_of,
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
        let is_changed =
            matches!(&self.open_dialog, OpenDialog::Group(dialog) if dialog.form.is_changed());
        if is_changed {
            self.ask(Pending::about(Question::LeaveGroupForm, Subject::Program));
        }
        is_changed
    }

    /// Closes the dialog at once. What it holds is gone.
    pub(super) fn close_dialogs_without_asking(&mut self) {
        self.open_dialog = OpenDialog::None;
        self.questions
            .retain(|pending| pending.question != Question::LeaveGroupForm);
    }

    /// Closes what is open for a database that is locked now. A database can be
    /// locked while the user works with another one: what is open for that one
    /// stays.
    pub(super) fn close_dialogs_of(&mut self, id: TabId) {
        if self.open_dialog.tab() == Some(id) {
            self.close_dialogs_without_asking();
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
            OpenDialog::Generator(_) => Dialog::Generator,
            OpenDialog::Group(_) => Dialog::Group,
            OpenDialog::Target(_) => Dialog::TargetGroup,
        };
        let shell = window.global::<Shell>();
        let before = shell.get_dialog();
        if before != dialog {
            // A closed dialog keeps nothing that was in it.
            match before {
                Dialog::Generator => self.clear_generator(window),
                Dialog::Group => self.clear_group(window),
                Dialog::TargetGroup => self.clear_target(window),
                Dialog::None | Dialog::About => {}
            }
        }
        match dialog {
            Dialog::Generator => self.show_generator(window),
            Dialog::Group => self.show_group(window),
            Dialog::TargetGroup => self.show_target(window),
            Dialog::None | Dialog::About => {}
        }
        shell.set_dialog(dialog);
        self.show_path_request(window);
    }
}
