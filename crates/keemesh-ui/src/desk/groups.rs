//! New groups and their properties (UI-15).

use keemesh_core::{
    edit,
    model::{Time, Uuid},
};
use slint::ComponentHandle;

use super::{
    Desk, Handle, connect,
    dialogs::OpenDialog,
    forms::{FormId, Reads},
    icon_picker::{IconForm, Picker},
    tab::TabId,
};
use crate::{
    generated::{self, MainWindow},
    presenter::{
        date,
        group_form::{GroupForm, Target},
    },
};

/// The dialog for a group.
pub(super) struct GroupDialog {
    /// Tells it apart from the editors and dialogs before it.
    number: u64,
    pub(super) tab: TabId,
    pub(super) form: GroupForm,
    pub(super) picker: Picker,
    pub(super) reads: Reads,
    /// Whether the user has tried to save. Only then a name that is missing
    /// is a mistake.
    is_tried: bool,
    problem: &'static str,
}

impl GroupDialog {
    pub(super) fn id(&self) -> FormId {
        FormId {
            tab: self.tab,
            number: self.number,
        }
    }

    /// Whether closing would lose something, be it a file that is still being
    /// read.
    pub(super) fn is_changed(&self) -> bool {
        self.form.is_changed() || self.reads.are_running()
    }

    pub(super) fn icon_form(&mut self) -> IconForm<'_> {
        IconForm {
            id: self.id(),
            choice: &mut self.form.icon,
            picker: &mut self.picker,
        }
    }
}

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<generated::GroupForm>();
        on_edited => |desk| desk.group_edited();
        on_set_expires => |desk, expires| desk.set_group_expires(expires);
        on_save => |desk| desk.save_group();
        on_cancel => |desk| desk.close_dialog();
    }
}

impl Desk {
    fn with_group(&mut self, act: impl FnOnce(&mut GroupDialog)) {
        if let OpenDialog::Group(dialog) = &mut self.open_dialog {
            act(dialog);
        }
    }

    pub(super) fn open_new_group(&mut self, id: TabId, parent: Uuid) {
        self.open_group_dialog(id, GroupForm::of_new(parent));
    }

    pub(super) fn open_group(&mut self, id: TabId, group: Uuid) {
        let (form, local) = (self.date_form(), self.local_time.as_ref());
        let database = self.tab(id).and_then(|tab| tab.session.database());
        let group = database.and_then(|database| database.group(group));
        let now = Time::now();
        match group.map(|group| GroupForm::of_existing(group, form, local, now)) {
            Some(Ok(form)) => self.open_group_dialog(id, form),
            Some(Err(error)) => self.report_problem(Some(id), error.code()),
            None => {}
        }
    }

    fn open_group_dialog(&mut self, id: TabId, form: GroupForm) {
        let window = self.window();
        let page = window.global::<generated::GroupForm>();
        let properties = &form.properties;
        page.set_name(properties.name.expose().into());
        page.set_notes(properties.notes.expose().into());
        page.set_expiry(form.expiry_text.as_str().into());
        self.next_editor += 1;
        self.open_dialog = OpenDialog::Group(Box::new(GroupDialog {
            number: self.next_editor,
            tab: id,
            form,
            picker: Picker::default(),
            reads: Reads::default(),
            is_tried: false,
            problem: "",
        }));
    }

    /// Takes over the texts of the dialog.
    fn group_edited(&mut self) {
        let window = self.window();
        let page = window.global::<generated::GroupForm>();
        self.with_group(|dialog| {
            dialog.form.expiry_text = page.get_expiry().into();
            let name = dialog.form.set_name(&page.get_name());
            let notes = dialog.form.set_notes(&page.get_notes());
            dialog.problem = name.and(notes).err().map_or("", |error| error.code());
        });
    }

    fn set_group_expires(&mut self, expires: bool) {
        let (form, local) = (self.date_form(), self.local_time.as_ref());
        // A year from today, for a group that had no date.
        let now = Time::now();
        let suggestion = date::day_in_months(now, 12, local);
        let suggestion = suggestion.map(|time| date::expiry_text(time, form, local));
        let mut is_empty = false;
        self.with_group(|dialog| {
            dialog.form.properties.expires = expires;
            is_empty = dialog.form.expiry_text.is_empty();
        });
        if expires && is_empty {
            self.set_expiry_of_group(&suggestion.unwrap_or_default());
        }
    }

    /// Puts a date into the field.
    pub(super) fn set_expiry_of_group(&mut self, text: &str) {
        let window = self.window();
        self.with_group(|dialog| {
            text.clone_into(&mut dialog.form.expiry_text);
            window
                .global::<generated::GroupForm>()
                .set_expiry(text.into());
        });
    }

    /// Saves the group as soon as all files for it were read.
    pub(super) fn save_group(&mut self) {
        let mut has_to_wait = false;
        self.with_group(|dialog| has_to_wait = dialog.reads.hold_up());
        if !has_to_wait {
            self.save_group_at_once();
        }
    }

    pub(super) fn save_group_at_once(&mut self) {
        let local = self.local_time.as_ref();
        let OpenDialog::Group(dialog) = &mut self.open_dialog else {
            return;
        };
        dialog.is_tried = true;
        let obstacles = dialog.form.obstacles(local);
        if obstacles
            .name
            .or(obstacles.expiry)
            .or(obstacles.notes)
            .is_some()
        {
            return;
        }
        let (id, target) = (dialog.tab, dialog.form.target);
        let mut properties = dialog.form.finish(local);
        let new_icons = dialog.form.icon.new.clone();
        let result = self.change_with_icons(id, &new_icons, |database, icons, now| {
            let icon = &mut properties.custom_icon;
            *icon = icon.map(|icon| icons.in_database(icon));
            match target {
                Target::New { parent } => {
                    edit::add_group(database, parent, &properties, now).map(Some)
                }
                Target::Existing { group } => {
                    edit::change_group(database, group, &properties, now).map(|_| None)
                }
            }
        });
        match result {
            Ok(new) => {
                self.open_dialog = OpenDialog::None;
                self.note_finished_change(id);
                if let Some(group) = new {
                    self.reveal_group(id, group);
                }
            }
            Err(code) => self.with_group(|dialog| dialog.problem = code),
        }
    }

    pub(super) fn show_group(&self, window: &MainWindow) {
        let OpenDialog::Group(dialog) = &self.open_dialog else {
            return;
        };
        let page = window.global::<generated::GroupForm>();
        let properties = &dialog.form.properties;
        let obstacles = dialog.form.obstacles(self.local_time.as_ref());
        let parent = match dialog.form.target {
            Target::New { parent } => self.name_of(dialog.tab, parent),
            Target::Existing { .. } => String::new(),
        };
        page.set_is_new(matches!(dialog.form.target, Target::New { .. }));
        page.set_parent(parent.into());
        let icon = &dialog.form.icon;
        if let Some(tab) = self.tab(dialog.tab) {
            page.set_icon(dialog.picker.icon(icon.chosen(), &tab.pictures));
        }
        self.show_icon_picker(window, dialog.tab, icon, &dialog.picker);
        page.set_waiting(dialog.reads.are_awaited());
        page.set_expires(properties.expires);
        let after_try = |code: Option<&'static str>| code.filter(|_| dialog.is_tried);
        page.set_name_problem(after_try(obstacles.name).unwrap_or_default().into());
        page.set_expiry_problem(after_try(obstacles.expiry).unwrap_or_default().into());
        let problem = if dialog.problem.is_empty() {
            after_try(obstacles.notes).unwrap_or_default()
        } else {
            dialog.problem
        };
        page.set_problem(problem.into());
    }

    pub(super) fn clear_group(&self, window: &MainWindow) {
        let page = window.global::<generated::GroupForm>();
        page.set_parent("".into());
        page.set_name("".into());
        page.set_notes("".into());
        page.set_expiry("".into());
        page.set_icon(generated::ObjectIcon::default());
        self.clear_icon_picker(window);
    }
}
