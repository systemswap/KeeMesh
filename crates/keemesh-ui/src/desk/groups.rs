//! New groups and their properties (UI-15).

use keemesh_core::{edit, model::Uuid};
use slint::ComponentHandle;

use super::{Desk, Handle, connect, dialogs::OpenDialog, tab::TabId};
use crate::{
    generated::{self, MainWindow},
    presenter::{
        date,
        group_form::{GroupForm, Target},
    },
};

/// The dialog for a group.
pub(super) struct GroupDialog {
    pub(super) tab: TabId,
    pub(super) form: GroupForm,
    /// Whether the user has tried to save. Only then a name that is missing
    /// is a mistake.
    is_tried: bool,
    problem: &'static str,
}

impl GroupDialog {
    fn new(tab: TabId, form: GroupForm) -> Self {
        Self {
            tab,
            form,
            is_tried: false,
            problem: "",
        }
    }
}

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<generated::GroupForm>();
        on_edited => |desk| desk.group_edited();
        on_choose_icon => |desk, number| desk.with_group(|dialog| {
            dialog.form.properties.icon = u32::try_from(number).unwrap_or(0);
            dialog.form.properties.custom_icon = None;
        });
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
        self.open_group_dialog(GroupDialog::new(id, GroupForm::of_new(parent)));
    }

    pub(super) fn open_group(&mut self, id: TabId, group: Uuid) {
        let (form, local) = (self.date_form(), self.local_time.as_ref());
        let database = self.tab(id).and_then(|tab| tab.session.database());
        let group = database.and_then(|database| database.group(group));
        match group.map(|group| GroupForm::of_existing(group, form, local)) {
            Some(Ok(form)) => self.open_group_dialog(GroupDialog::new(id, form)),
            Some(Err(error)) => self.report_problem(Some(id), error.code()),
            None => {}
        }
    }

    fn open_group_dialog(&mut self, dialog: GroupDialog) {
        let window = self.window();
        let page = window.global::<generated::GroupForm>();
        let properties = &dialog.form.properties;
        page.set_name(properties.name.expose().into());
        page.set_notes(properties.notes.expose().into());
        page.set_expiry(dialog.form.expiry_text.as_str().into());
        self.open_dialog = OpenDialog::Group(dialog);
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
        let now = keemesh_core::model::Time::now();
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

    pub(super) fn save_group(&mut self) {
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
        let properties = dialog.form.finish(local);
        let result = match target {
            Target::New { parent } => self
                .change(id, |database, now| {
                    edit::add_group(database, parent, &properties, now)
                })
                .map(Some),
            Target::Existing { group } => self
                .change(id, |database, now| {
                    edit::change_group(database, group, &properties, now)
                })
                .map(|_| None),
        };
        match result {
            Ok(new) => {
                self.open_dialog = OpenDialog::None;
                if let Some(group) = new {
                    self.reveal_group(id, group);
                }
            }
            Err(code) => self.with_group(|dialog| dialog.problem = code),
        }
    }

    /// Saves what is in the dialog if that is possible without a question.
    /// For the lock (SEC-03).
    pub(super) fn save_group_without_asking(&mut self) {
        if matches!(&self.open_dialog, OpenDialog::Group(dialog) if dialog.form.is_changed()) {
            self.save_group();
        }
    }

    pub(super) fn show_group(&self, window: &MainWindow) {
        let OpenDialog::Group(dialog) = &self.open_dialog else {
            return;
        };
        let page = window.global::<generated::GroupForm>();
        let Some(tab) = self.tab(dialog.tab) else {
            return;
        };
        let Some(database) = tab.session.database() else {
            return;
        };
        let properties = &dialog.form.properties;
        let obstacles = dialog.form.obstacles(self.local_time.as_ref());
        let (parent, is_topmost) = match dialog.form.target {
            Target::New { parent } => (self.name_of(dialog.tab, parent), false),
            Target::Existing { group } => (String::new(), group == database.root.uuid),
        };
        page.set_is_new(matches!(dialog.form.target, Target::New { .. }));
        page.set_parent(parent.into());
        page.set_is_topmost(is_topmost);
        let icon = crate::presenter::icon::IconRef {
            number: properties.icon,
            custom: properties.custom_icon,
        };
        page.set_icon(tab.pictures.icon(icon, database));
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
    }
}
