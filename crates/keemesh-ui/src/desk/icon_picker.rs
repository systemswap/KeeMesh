//! Chooses the icon of an entry or a group (ICON-21a, ICON-31).
//!
//! The entry editor and the dialog of a group show the same list. What is
//! chosen or added belongs to the form, see `presenter::icon_choice`; only
//! deleting an icon works on the database at once.

use std::collections::HashMap;

use keemesh_core::{
    model::{Database, Uuid},
    secret::SharedText,
};
use slint::{ComponentHandle, Image, Model};

use super::{
    Desk, Handle, connect,
    convert::{index, line, place},
    dialogs::OpenDialog,
    forms::FormId,
    icon_files::Goal,
    pictures::Pictures,
    tab::TabId,
};
use crate::{
    generated::{
        IconPicker, ImportNote, MainWindow, NamedIcon, ObjectIcon, PictureState, StandardIcons,
    },
    presenter::{
        icon::{self, IconRef, NameSearch},
        icon_choice::IconChoice,
        import::{Note, Report},
    },
};

/// What the user sees in the list of a form.
#[derive(Default)]
pub(super) struct Picker {
    search: String,
    report: Report,
    pub(super) is_importing: bool,
    /// The icon at which its menu was opened last.
    pub(super) pointed: Option<Uuid>,
    /// The pictures of the icons that only the form has.
    pictures: HashMap<Uuid, Image>,
}

impl Picker {
    pub(super) fn keep_picture(&mut self, icon: Uuid, image: Image) {
        self.pictures.insert(icon, image);
    }

    /// The icon as the window draws it.
    pub(super) fn icon(&self, icon: IconRef, pictures: &Pictures) -> ObjectIcon {
        match icon.custom.and_then(|custom| self.pictures.get(&custom)) {
            Some(image) => ObjectIcon {
                number: i32::try_from(icon.number).unwrap_or(0),
                state: PictureState::Ready,
                picture: image.clone(),
            },
            None => pictures.icon(icon),
        }
    }
}

/// The icon in a form, for the functions that work for both kinds of forms.
pub(super) struct IconForm<'a> {
    pub(super) id: FormId,
    pub(super) choice: &'a mut IconChoice,
    pub(super) picker: &'a mut Picker,
}

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<IconPicker>();
        on_find => |desk, text| {
            desk.with_icon_form(|form, _| form.picker.search = text.into());
        };
        on_choose_built_in => |desk, index| desk.choose_built_in_icon(index);
        on_choose_own => |desk, index| {
            desk.with_icon_form(|form, database| {
                let listed = listed(database, form.choice, &form.picker.search);
                if let Some((icon, _)) = place(index).and_then(|index| listed.get(index)) {
                    form.choice.choose_own(*icon);
                }
            });
        };
        on_point_at => |desk, index| {
            desk.with_icon_form(|form, database| {
                let listed = listed(database, form.choice, &form.picker.search);
                let icon = place(index).and_then(|index| listed.get(index));
                form.picker.pointed = icon.map(|(icon, _)| *icon);
            });
        };
        on_add => |desk| if let Some(id) = desk.with_icon_form(|form, _| form.id) {
            desk.choose_pictures(Goal::Form(id));
        };
        on_remove => |desk| desk.remove_chosen_icon();
    }
}

/// The icons of the database and those of the form whose names fit.
fn listed(database: &Database, choice: &IconChoice, search: &str) -> Vec<(Uuid, SharedText)> {
    let own = icon::own_icons(database).into_iter();
    let own = own.map(|icon| (icon.uuid, icon.name));
    let new = choice.new.iter();
    let new = new.map(|icon| (icon.uuid, icon.name.as_str().into()));
    let search = NameSearch::new(search);
    let fits = |(_, name): &(Uuid, SharedText)| search.finds(name.expose());
    let mut all: Vec<_> = own.chain(new).filter(fits).collect();
    if !choice.new.is_empty() {
        all.sort_by_cached_key(|(_, name)| icon::place_of(name.expose()));
    }
    all
}

/// What the window says about files that did not become an icon.
pub(super) fn import_notes(report: &Report) -> Vec<ImportNote> {
    let note = |note: &Note| match note {
        Note::Rejected { code, files } => ImportNote {
            files: files.join(", ").into(),
            problem: (*code).into(),
            ..ImportNote::default()
        },
        Note::Known { file, name } => ImportNote {
            files: file.into(),
            name: name.into(),
            ..ImportNote::default()
        },
    };
    report.notes().iter().map(note).collect()
}

impl Desk {
    /// Acts on the form in which an icon can be chosen now, together with its
    /// database. A dialog lies above the editor.
    fn with_icon_form<T>(&mut self, act: impl FnOnce(IconForm<'_>, &Database) -> T) -> Option<T> {
        let id = match &self.open_dialog {
            OpenDialog::Group(dialog) => Some(dialog.tab),
            _ => self.usable_tab(),
        };
        let tab = self.tabs.iter_mut().find(|tab| Some(tab.id) == id)?;
        let database = tab.session.database()?;
        let form = match &mut self.open_dialog {
            OpenDialog::Group(dialog) => dialog.icon_form(),
            _ => tab.editor.as_mut()?.icon_form(tab.id),
        };
        Some(act(form, database))
    }

    /// The form for which pictures were chosen, if it is still open.
    pub(super) fn icon_form(&mut self, id: FormId) -> Option<IconForm<'_>> {
        let dialog = match &mut self.open_dialog {
            OpenDialog::Group(dialog) => Some(dialog.icon_form()),
            _ => None,
        };
        let editors = self.tabs.iter_mut().filter_map(|tab| {
            let tab_id = tab.id;
            tab.editor.as_mut().map(|editor| editor.icon_form(tab_id))
        });
        dialog.into_iter().chain(editors).find(|form| form.id == id)
    }

    /// The numbers of the built-in icons whose names fit.
    fn built_in_icons(&self, search: &str) -> Vec<i32> {
        let names = self.window().global::<StandardIcons>().get_names();
        let search = NameSearch::new(search);
        let numbers = (0..).zip(names.iter());
        let found = numbers.filter(|(_, name)| search.finds(name));
        found.map(|(number, _)| number).collect()
    }

    fn choose_built_in_icon(&mut self, index: i32) {
        let search = self.with_icon_form(|form, _| form.picker.search.clone());
        let numbers = self.built_in_icons(&search.unwrap_or_default());
        let number = place(index).and_then(|index| numbers.get(index));
        if let Some(number) = number.and_then(|number| u32::try_from(*number).ok()) {
            self.with_icon_form(|form, _| form.choice.choose_built_in(number));
        }
    }

    /// An icon that only the form has goes at once. One of the database goes
    /// only after a question.
    fn remove_chosen_icon(&mut self) {
        let of_the_database = self.with_icon_form(|form, _| {
            let icon = form.choice.chosen().custom?;
            if form.choice.take_back(icon) {
                form.picker.pictures.remove(&icon);
                None
            } else {
                Some((form.id.tab, icon))
            }
        });
        if let Some((id, icon)) = of_the_database.flatten() {
            self.ask_to_remove_icons(id, vec![icon]);
        }
    }

    /// Shows that pictures are being read for a form or for the list in the
    /// settings, and what has come of the last ones.
    pub(super) fn note_icon_import(&mut self, goal: Goal, is_running: bool, report: Report) {
        let Some(form) = goal.form() else {
            self.icon_list.note_import(goal.tab(), is_running, report);
            return;
        };
        if let Some(form) = self.icon_form(form) {
            form.picker.is_importing = is_running;
            form.picker.report = report;
        }
    }

    /// Shows the list for a form of the database in this tab.
    pub(super) fn show_icon_picker(
        &self,
        window: &MainWindow,
        id: TabId,
        choice: &IconChoice,
        picker: &Picker,
    ) {
        let Some((tab, database)) = self
            .tab(id)
            .and_then(|tab| Some((tab, tab.session.database()?)))
        else {
            return;
        };
        let page = window.global::<IconPicker>();
        let chosen = choice.chosen();
        let own = listed(database, choice, &picker.search);
        let chosen_own = own
            .iter()
            .position(|(icon, _)| Some(*icon) == chosen.custom);
        let rows = own.iter().map(|(icon, name)| {
            let icon = IconRef {
                number: 0,
                custom: Some(*icon),
            };
            NamedIcon {
                icon: picker.icon(icon, &tab.pictures),
                name: line(name.expose()),
            }
        });
        self.lists.picked_icons.set(rows.collect());
        let built_in = self.built_in_icons(&picker.search);
        let number = i32::try_from(chosen.number).unwrap_or(0);
        let known = window.global::<StandardIcons>().invoke_known(number);
        let chosen_built_in = built_in.iter().position(|number| *number == known);
        // The own picture is shown in place of the built-in icon.
        let is_own = has_picture(chosen, database, choice);
        self.lists.built_in_icons.set(built_in);
        self.lists.picker_notes.set(import_notes(&picker.report));
        // The marks count the rows, so the rows come first.
        page.set_own_current(index(chosen_own));
        page.set_built_in_current(index(chosen_built_in.filter(|_| !is_own)));
        page.set_removable(is_own);
        page.set_importing(picker.is_importing);
        if page.get_search() != picker.search.as_str() {
            page.set_search(picker.search.as_str().into());
        }
    }

    pub(super) fn clear_icon_picker(&self, window: &MainWindow) {
        let page = window.global::<IconPicker>();
        page.set_search("".into());
        page.set_own_current(-1);
        page.set_removable(false);
        self.lists.picked_icons.set(Vec::new());
        self.lists.picker_notes.set(Vec::new());
    }
}

/// Whether the chosen icon is one with a picture that exists. A reference to
/// one that is missing shows the built-in icon (ICON-22).
fn has_picture(chosen: IconRef, database: &Database, choice: &IconChoice) -> bool {
    let Some(custom) = chosen.custom else {
        return false;
    };
    choice.new.iter().any(|new| new.uuid == custom) || database.meta.custom_icon(custom).is_some()
}
