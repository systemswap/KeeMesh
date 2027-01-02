//! What menus, toolbar buttons and shortcuts do (UI-13).

use keemesh_core::{
    edit::{self, Deletion},
    model::{Uuid, field_name},
};
use keemesh_service::Occasion;
use slint::ComponentHandle;

use super::{
    Desk, Handle, connect,
    dialogs::OpenDialog,
    questions::{Pending, Subject},
    switching::Wish,
    tab::TabId,
};
use crate::{
    generated::{Command, Commands, FileDialogTexts, IconList, MainWindow, Page, Question},
    presenter::shortened::{LINE, beginning},
};

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<Commands>();
        on_run => |desk, command| desk.run(command);
    }
}

impl Desk {
    /// Runs a command. One that does not fit the page does nothing.
    pub(super) fn run(&mut self, command: Command) {
        match command {
            Command::Lock => self.lock_current(),
            Command::LockAll => self.lock_all(Occasion::Lock),
            Command::CloseTab => {
                if let Some(id) = self.current_tab() {
                    self.leave(id, Occasion::Close);
                }
            }
            Command::NextTab => self.step_tab(true),
            Command::PreviousTab => self.step_tab(false),
            Command::StartPage => self.go_to_start(),
            Command::Generator => self.open_generator(None),
            Command::DatabaseSettings => self.open_database_settings(),
            Command::Preferences => self.open_preferences(),
            Command::About => self.open_dialog = OpenDialog::About,
            Command::Save => self.save_by_command(),
            Command::ReplaceIcon | Command::RenameIcon | Command::RemoveIcon => {
                self.run_for_icon(command);
            }
            Command::Search if self.changeable_icons().is_some() => {
                let window = self.window();
                let icons = window.global::<IconList>();
                icons.set_search_requests(icons.get_search_requests().wrapping_add(1));
            }
            _ => self.run_beside_the_tree(command),
        }
    }

    /// Runs a command of the page with the tree. The list is not there while
    /// an editor is open, so nothing acts on what is selected in it (UI-12).
    fn run_beside_the_tree(&mut self, command: Command) {
        let Some(id) = self.usable_tab() else { return };
        let Some(tab) = self.tab(id) else { return };
        match command {
            // They cover the search, and an editor that may be open.
            _ if tab.page() == Page::DatabaseSettings => {}
            // Beside an editor the field is there already.
            Command::Search if !self.is_compact => self.open_search(id),
            Command::Search => self.turn_to(id, Wish::Run(command)),
            _ if tab.page() == Page::Main => self.run_in_browser(id, command),
            Command::NewEntry | Command::NewGroup if !tab.session.is_read_only() => {
                self.turn_to(id, Wish::Run(command));
            }
            _ => {}
        }
    }

    /// Runs a command for what is selected in the tree or in the list.
    pub(super) fn run_in_browser(&mut self, id: TabId, command: Command) {
        let Some(tab) = self.tab(id) else { return };
        let (entry, group) = (tab.entry(), tab.view.group);
        let for_new = tab.group_for_new();
        let is_read_only = tab.session.is_read_only();
        match command {
            Command::Search => self.open_search(id),
            Command::CopyUserName => self.copy_field(field_name::USER_NAME),
            Command::CopyPassword => self.copy_field(field_name::PASSWORD),
            Command::CopyCode => self.copy_first_code(),
            Command::CopyAddress => self.copy_field(field_name::URL),
            Command::OpenAddress => self.open_entry_address(),
            Command::History => {
                if let Some(entry) = entry {
                    self.open_history(id, entry);
                }
            }
            // Everything below changes the database.
            _ if is_read_only => {}
            Command::NewEntry => self.open_new_entry(id, for_new),
            Command::EditEntry => {
                if let Some(entry) = entry {
                    self.open_entry(id, entry);
                }
            }
            Command::DeleteEntry => {
                if let Some(entry) = entry {
                    self.delete(id, entry, Question::DeleteEntryForGood);
                }
            }
            Command::MoveEntry => {
                if let Some(entry) = entry {
                    self.choose_target(id, entry);
                }
            }
            Command::NewGroup => self.open_new_group(id, for_new),
            Command::EditGroup => self.open_group(id, group),
            Command::MoveGroup => self.choose_target(id, group),
            Command::DeleteGroup => self.delete(id, group, Question::DeleteGroupForGood),
            Command::EmptyRecycleBin => self.ask_to_empty_recycle_bin(id),
            _ => {}
        }
    }

    fn lock_current(&mut self) {
        if let Some(id) = self
            .current_tab()
            .filter(|id| self.tab(*id).is_some_and(super::Tab::has_content))
        {
            self.leave(id, Occasion::Lock);
        }
    }

    /// Ctrl+S. In the editor it saves the entry; with automatic saving there
    /// is nothing else to do (DB-08a). The settings can show the icons of a
    /// database that is not saved.
    fn save_by_command(&mut self) {
        let icons = self.changeable_icons();
        let Some(id) = self.usable_tab().or(icons) else {
            return;
        };
        if self.page() == Page::EntryEditor {
            self.save_editor(id);
        } else {
            self.save(id);
        }
    }

    /// Deletes a group or an entry. What cannot go to the recycle bin is only
    /// deleted after a question.
    fn delete(&mut self, id: TabId, object: Uuid, question: Question) {
        let name = self.name_of(id, object);
        let bin = self.window().global::<FileDialogTexts>().get_recycle_bin();
        // The page of an entry must not follow it into the recycle bin.
        let has_page = self.tab(id).is_some_and(|tab| tab.view.is_entry_open);
        self.close_entry_page(id);
        match self.change(id, |database, now| {
            edit::delete(database, object, &bin, now)
        }) {
            Ok(Deletion::Recycled) => {}
            Ok(Deletion::WouldBePermanent(_)) => {
                self.ask(Pending::about(question, Subject::Object(id, object)).named(name));
                self.reopen_entry_page(id, has_page);
            }
            Err(code) => {
                self.report_problem(Some(id), code);
                self.reopen_entry_page(id, has_page);
            }
        }
    }

    /// The name of a group or an entry for a question or a title.
    pub(super) fn name_of(&self, id: TabId, object: Uuid) -> String {
        let database = self.tab(id).and_then(|tab| tab.session.database());
        let name = database.and_then(|database| {
            let entry = database.entry(object).map(|entry| entry.current.title());
            entry.or_else(|| Some(database.group(object)?.name()))
        });
        beginning(name.unwrap_or_default(), LINE).into_owned()
    }

    fn ask_to_empty_recycle_bin(&mut self, id: TabId) {
        let database = self.tab(id).and_then(|tab| tab.session.database());
        let bin = database.and_then(edit::recycle_bin);
        let Some(bin) = bin else { return };
        // The entries in all groups of the recycle bin.
        let mut count = 0;
        let mut open = vec![bin];
        while let Some(group) = open.pop() {
            count += group.entries.len();
            open.extend(&group.groups);
        }
        self.ask(Pending::about(Question::EmptyRecycleBin, Subject::Tab(id)).with_count(count));
    }
}
