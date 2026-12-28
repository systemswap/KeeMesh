//! What menus, toolbar buttons and shortcuts do (UI-13).

use keemesh_core::{
    edit::{self, Deletion},
    model::{Uuid, field_name},
};
use keemesh_service::Occasion;
use slint::ComponentHandle;

use super::{
    Desk, Handle, Place, connect,
    dialogs::OpenDialog,
    questions::{Pending, Subject},
    switching::Wish,
    tab::TabId,
};
use crate::generated::{
    Browser, Command, Commands, FileDialogTexts, IconList, MainWindow, MenuEntry, Page, Question,
};

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<Commands>();
        on_run => |desk, command| desk.run(command);
    }
}

fn row(command: Command) -> MenuEntry {
    MenuEntry {
        command,
        disabled: false,
        separated: false,
    }
}

impl MenuEntry {
    fn separated(self) -> Self {
        Self {
            separated: true,
            ..self
        }
    }

    fn enabled_if(self, is_enabled: bool) -> Self {
        Self {
            disabled: !is_enabled,
            ..self
        }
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
            Command::StartPage => self.go_to(Place::Start),
            Command::Generator => self.open_generator(None),
            Command::Preferences => self.open_preferences(),
            Command::About => self.open_dialog = OpenDialog::About,
            Command::Save => self.save_by_command(),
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
            Command::Search => {
                let window = self.window();
                let browser = window.global::<Browser>();
                browser.set_search_requests(browser.get_search_requests().wrapping_add(1));
            }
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
            Command::CopyUserName => self.copy_field(field_name::USER_NAME),
            Command::CopyPassword => self.copy_field(field_name::PASSWORD),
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
        if self.tab(id).is_some_and(|tab| tab.editor.is_some()) {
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
        match self.change(id, |database, now| {
            edit::delete(database, object, &bin, now)
        }) {
            Ok(Deletion::Recycled) => {}
            Ok(Deletion::WouldBePermanent(_)) => {
                self.ask(Pending::about(question, Subject::Object(id, object)).named(name));
            }
            Err(code) => self.report_problem(Some(id), code),
        }
    }

    /// The name of a group or an entry for a question or a title.
    pub(super) fn name_of(&self, id: TabId, object: Uuid) -> String {
        let database = self.tab(id).and_then(|tab| tab.session.database());
        let name = database.and_then(|database| {
            let entry = database.entry(object).map(|entry| entry.current.title());
            entry.or_else(|| Some(database.group(object)?.name()))
        });
        name.unwrap_or_default().to_owned()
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

    /// The menus of the main view, for what is selected.
    pub(super) fn show_menus(&self, id: TabId) {
        let Some(tab) = self.tab(id) else { return };
        let Some(database) = tab.session.database() else {
            return;
        };
        let can_change = !tab.session.is_read_only();
        let details = tab.view.details.as_ref();
        let has = |name: &str| {
            details.is_some_and(|details| {
                details
                    .fields
                    .iter()
                    .any(|field| field.name.expose() == name)
            })
        };
        let has_entry = details.is_some();
        let has_history = details.is_some_and(|details| details.earlier_versions > 0);
        self.lists.entry_menu.set(vec![
            row(Command::EditEntry).enabled_if(has_entry && can_change),
            row(Command::History).enabled_if(has_history),
            row(Command::CopyUserName)
                .separated()
                .enabled_if(has(field_name::USER_NAME)),
            row(Command::CopyPassword).enabled_if(has(field_name::PASSWORD)),
            row(Command::CopyAddress).enabled_if(has(field_name::URL)),
            row(Command::OpenAddress).enabled_if(has(field_name::URL)),
            row(Command::MoveEntry)
                .separated()
                .enabled_if(has_entry && can_change),
            row(Command::DeleteEntry).enabled_if(has_entry && can_change),
        ]);

        let is_topmost = tab.view.group == database.root.uuid;
        let bin = edit::recycle_bin(database);
        let is_bin = bin.is_some_and(|bin| bin.uuid == tab.view.group);
        let mut group_menu = vec![
            row(Command::NewEntry).enabled_if(can_change),
            row(Command::NewGroup).enabled_if(can_change),
            row(Command::EditGroup).separated().enabled_if(can_change),
            row(Command::MoveGroup).enabled_if(can_change && !is_topmost),
            row(Command::DeleteGroup).enabled_if(can_change && !is_topmost),
        ];
        if is_bin {
            let is_empty = bin.is_none_or(|bin| bin.entries.is_empty() && bin.groups.is_empty());
            let empty = row(Command::EmptyRecycleBin).separated();
            group_menu.push(empty.enabled_if(can_change && !is_empty));
        }
        self.lists.group_menu.set(group_menu);

        self.lists.main_menu.set(vec![
            row(Command::NewGroup).enabled_if(can_change),
            row(Command::Generator),
            row(Command::LockAll).separated(),
            row(Command::CloseTab),
            row(Command::Preferences).separated(),
            row(Command::About),
        ]);
    }
}
