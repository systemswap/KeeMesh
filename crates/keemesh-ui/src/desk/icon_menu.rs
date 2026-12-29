//! The menu of a custom icon: another picture, another name, away (ICON-21b).
//!
//! It is the same one in the list of a form and in the settings. In a form it
//! is about the icon at which it was opened, which need not be the chosen one.

use keemesh_core::model::Uuid;

use super::{
    Desk, dialogs::OpenDialog, forms::FormId, icon_files::Goal, icon_picker::Picker, menus::row,
    tab::TabId,
};
use crate::{
    generated::{Command, MenuEntry},
    presenter::icon_choice::IconChoice,
};

/// An icon in the list of a form.
struct Pointed {
    tab: TabId,
    form: FormId,
    icon: Uuid,
}

impl Desk {
    /// The form in which an icon can be chosen now, to look at it. A dialog
    /// lies above the editor.
    fn form_with_icons(&self) -> Option<(FormId, &IconChoice, &Picker)> {
        if let OpenDialog::Group(dialog) = &self.open_dialog {
            return Some((dialog.id(), &dialog.form.icon, &dialog.picker));
        }
        let tab = self.tab(self.usable_tab()?)?;
        let editor = tab.editor.as_ref()?;
        Some((editor.id(tab.id), &editor.draft.icon, &editor.picker))
    }

    /// The icon in a form at which the menu was opened, if it is still there.
    fn pointed_icon(&self) -> Option<Pointed> {
        let (form, choice, picker) = self.form_with_icons()?;
        let icon = picker.pointed?;
        let database = self.tab(form.tab)?.session.database()?;
        let is_there = choice.new.get(icon).is_some() || database.meta.custom_icon(icon).is_some();
        is_there.then_some(Pointed {
            tab: form.tab,
            form,
            icon,
        })
    }

    /// The name of the icon and the rows. There are none where nothing can be
    /// changed.
    pub(super) fn icon_menu(&self) -> (String, Vec<MenuEntry>) {
        if self.database_of_icons().is_some() {
            return self.icon_menu_in_settings();
        }
        let Some(pointed) = self.pointed_icon() else {
            return (String::new(), Vec::new());
        };
        let form = self.form_with_icons();
        let is_importing = form.is_some_and(|(_, _, picker)| picker.is_importing);
        let rows = vec![
            row(Command::ReplaceIcon).enabled_if(!is_importing),
            row(Command::RenameIcon),
        ];
        let name = self.name_in_form(pointed.form, pointed.icon);
        let name = name.or_else(|| {
            let name = self.icon_name(pointed.tab, pointed.icon)?;
            Some(name.expose().to_owned())
        });
        (name.unwrap_or_default(), rows)
    }

    /// For the icons that are selected in the settings.
    fn icon_menu_in_settings(&self) -> (String, Vec<MenuEntry>) {
        let icons = self.icon_list.selected();
        let Some(id) = self.changeable_icons().filter(|_| !icons.is_empty()) else {
            return (String::new(), Vec::new());
        };
        let single = match icons[..] {
            [icon] => self.icon_name(id, icon),
            _ => None,
        };
        let is_importing = self.icon_list.is_importing(id);
        let rows = vec![
            row(Command::ReplaceIcon).enabled_if(single.is_some() && !is_importing),
            row(Command::RenameIcon).enabled_if(single.is_some()),
            row(Command::RemoveIcon).separated(),
        ];
        let name = single.map(|name| name.expose().to_owned());
        (name.unwrap_or_default(), rows)
    }

    /// Runs a command of the menu.
    pub(super) fn run_for_icon(&mut self, command: Command) {
        if self.database_of_icons().is_some() {
            match command {
                Command::ReplaceIcon => self.replace_selected_icon(),
                Command::RenameIcon => self.rename_selected_icon(),
                _ => self.remove_selected_icons(),
            }
        } else if let Some(Pointed { tab, form, icon }) = self.pointed_icon() {
            let form = Some(form);
            match command {
                Command::ReplaceIcon => self.choose_pictures(Goal::Replace { tab, form, icon }),
                Command::RenameIcon => self.open_icon_name(tab, form, icon),
                _ => {}
            }
        }
    }

    /// The name of an icon that only a form has.
    pub(super) fn name_in_form(&self, form: FormId, icon: Uuid) -> Option<String> {
        let (_, choice, _) = self.form_with_icons().filter(|(id, ..)| *id == form)?;
        choice.new.get(icon).map(|icon| icon.name.clone())
    }

    /// The list of a form that is open.
    pub(super) fn picker_of(&self, form: FormId) -> Option<&Picker> {
        let shown = self.form_with_icons().filter(|(id, ..)| *id == form);
        shown.map(|(_, _, picker)| picker)
    }
}
