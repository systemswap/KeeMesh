//! The rows of the menus, for what is selected (UI-13, UI-15, UI-23). Which
//! ones there are is decided here for both layouts.

use keemesh_core::{edit, model::field_name};

use super::{Desk, tab::Tab};
use crate::{
    generated::{Command, MenuEntry},
    presenter::details::OneTimeCode,
};

pub(super) fn row(command: Command) -> MenuEntry {
    MenuEntry {
        command,
        disabled: false,
        separated: false,
    }
}

impl MenuEntry {
    pub(super) fn separated(self) -> Self {
        Self {
            separated: true,
            ..self
        }
    }

    pub(super) fn enabled_if(self, is_enabled: bool) -> Self {
        Self {
            disabled: !is_enabled,
            ..self
        }
    }
}

impl Desk {
    /// The menus of the wide layout.
    pub(super) fn show_menus(&self, tab: &Tab) {
        let menus = if self.is_compact {
            Default::default()
        } else {
            [self.entry_menu(tab), self.group_menu(tab), self.main_menu()]
        };
        let [of_entry, of_group, main] = menus;
        self.lists.entry_menu.set(of_entry);
        self.lists.group_menu.set(of_group);
        self.lists.main_menu.set(main);
    }

    /// For the selected entry.
    pub(super) fn entry_menu(&self, tab: &Tab) -> Vec<MenuEntry> {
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
        let mut menu = vec![
            row(Command::EditEntry).enabled_if(has_entry && can_change),
            row(Command::History).enabled_if(has_history),
            row(Command::CopyUserName)
                .separated()
                .enabled_if(has(field_name::USER_NAME)),
            row(Command::CopyPassword).enabled_if(has(field_name::PASSWORD)),
        ];
        // The wide layout has the code with its own button in view (UI-10).
        let has_code = details.is_some_and(|details| {
            let mut codes = details.codes.iter();
            codes.any(|code| OneTimeCode::setup(code).is_some())
        });
        if self.is_compact && has_code {
            menu.push(row(Command::CopyCode));
        }
        menu.extend([
            row(Command::CopyAddress).enabled_if(has(field_name::URL)),
            row(Command::OpenAddress).enabled_if(has(field_name::URL)),
            row(Command::MoveEntry)
                .separated()
                .enabled_if(has_entry && can_change),
            row(Command::DeleteEntry).enabled_if(has_entry && can_change),
        ]);
        menu
    }

    /// The same on the page of the entry, which has a button for the editor.
    pub(super) fn menu_of_page(&self, tab: &Tab) -> Vec<MenuEntry> {
        let mut menu = self.entry_menu(tab);
        menu.retain(|row| row.command != Command::EditEntry);
        menu
    }

    /// For the selected group.
    pub(super) fn group_menu(&self, tab: &Tab) -> Vec<MenuEntry> {
        let Some(database) = tab.session.database() else {
            return Vec::new();
        };
        let can_change = !tab.session.is_read_only();
        let is_topmost = tab.view.group == database.root.uuid;
        let bin = edit::recycle_bin(database);
        let is_bin = bin.is_some_and(|bin| bin.uuid == tab.view.group);
        let mut menu = vec![
            row(Command::NewEntry).enabled_if(can_change),
            row(Command::NewGroup).enabled_if(can_change),
            row(Command::EditGroup).separated().enabled_if(can_change),
            row(Command::MoveGroup).enabled_if(can_change && !is_topmost),
            row(Command::DeleteGroup).enabled_if(can_change && !is_topmost),
        ];
        if is_bin {
            let is_empty = bin.is_none_or(|bin| bin.entries.is_empty() && bin.groups.is_empty());
            let empty = row(Command::EmptyRecycleBin).separated();
            menu.push(empty.enabled_if(can_change && !is_empty));
        }
        menu
    }

    /// What belongs to no group and to no entry. On a page without the
    /// content of a database only what is of use there.
    pub(super) fn main_menu(&self) -> Vec<MenuEntry> {
        let tab = self.current_tab().and_then(|id| self.tab(id));
        let open = tab.filter(|tab| tab.has_content());
        let mut menu = Vec::new();
        if let Some(tab) = open {
            if !self.is_compact {
                let can_change = !tab.session.is_read_only();
                menu.push(row(Command::NewGroup).enabled_if(can_change));
            } else if !self.config.settings.save_automatically {
                let can_save = !tab.session.is_settled() && !tab.saving.is_running();
                menu.push(row(Command::Save).enabled_if(can_save));
            }
        }
        menu.push(row(Command::Generator));
        let mut of_databases = Vec::new();
        if open.is_some() {
            of_databases.push(row(Command::DatabaseSettings));
        }
        if self.tabs.iter().any(Tab::has_content) {
            of_databases.push(row(Command::LockAll));
        }
        if tab.is_some() {
            of_databases.push(row(Command::CloseTab));
        }
        if let Some(first) = of_databases.first_mut() {
            *first = first.clone().separated();
        }
        menu.extend(of_databases);
        menu.extend([row(Command::Preferences).separated(), row(Command::About)]);
        menu
    }

    /// For the button "New".
    pub(super) fn menu_for_new() -> Vec<MenuEntry> {
        vec![row(Command::NewEntry), row(Command::NewGroup)]
    }

    /// Below the list of the open databases (UI-27).
    pub(super) fn way_to_databases() -> Vec<MenuEntry> {
        vec![row(Command::StartPage).separated()]
    }
}
