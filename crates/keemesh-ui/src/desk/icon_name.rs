//! The dialog for another name of an icon (ICON-12, ICON-21).

use keemesh_core::{
    edit,
    model::{Time, Uuid},
};
use slint::ComponentHandle;

use super::{
    Desk, Handle, connect,
    forms::FormId,
    questions::{Pending, Subject},
    tab::TabId,
};
use crate::{
    generated::{IconRenaming, MainWindow, ObjectIcon, Question},
    presenter::{icon::IconRef, problem},
};

pub(super) struct IconNameDialog {
    pub(super) tab: TabId,
    /// The form in which the user has asked for it. It can have an icon that is
    /// not in the database yet.
    form: Option<FormId>,
    icon: Uuid,
    before: String,
    name: String,
    problem: &'static str,
}

impl IconNameDialog {
    pub(super) fn is_changed(&self) -> bool {
        self.name.trim() != self.before
    }
}

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<IconRenaming>();
        on_edited => |desk, name| if let Some(dialog) = &mut desk.icon_naming {
            dialog.name = name.into();
            dialog.problem = "";
        };
        on_save => |desk| desk.save_icon_name();
        on_cancel => |desk| desk.close_icon_name();
    }
}

impl Desk {
    pub(super) fn open_icon_name(&mut self, id: TabId, form: Option<FormId>, icon: Uuid) {
        let of_the_form = form.and_then(|form| self.name_in_form(form, icon));
        let of_the_database = || Some(self.icon_name(id, icon)?.expose().to_owned());
        let Some(name) = of_the_form.or_else(of_the_database) else {
            return;
        };
        let window = self.window();
        window
            .global::<IconRenaming>()
            .set_name(name.as_str().into());
        self.icon_naming = Some(IconNameDialog {
            tab: id,
            form,
            icon,
            before: name.clone(),
            name,
            problem: "",
        });
    }

    /// Closes the dialog, unless the new name would be lost.
    pub(super) fn close_icon_name(&mut self) {
        let naming = self.icon_naming.as_ref();
        if naming.is_some_and(IconNameDialog::is_changed) {
            self.ask(Pending::about(Question::LeaveIconName, Subject::Program));
        } else {
            self.icon_naming = None;
        }
    }

    /// Saves the new name, if the dialog is open, and closes it.
    pub(super) fn save_icon_name(&mut self) {
        let Some(dialog) = &self.icon_naming else {
            return;
        };
        let (id, form, icon) = (dialog.tab, dialog.form, dialog.icon);
        let name = dialog.name.trim().to_owned();
        let result = if !dialog.is_changed() {
            Ok(())
        } else if name.is_empty() {
            Err(problem::NAME_MISSING)
        } else if let Some(result) = self.rename_in_form(form, icon, &name) {
            result
        } else {
            self.change(id, |database, now| {
                edit::rename_icon(database, icon, &name, now).map(|_| ())
            })
        };
        match result {
            Ok(()) => self.icon_naming = None,
            Err(code) => {
                if let Some(dialog) = &mut self.icon_naming {
                    dialog.problem = code;
                }
            }
        }
    }

    /// Gives an icon that only the form has another name. `None` if it is one
    /// of the database.
    fn rename_in_form(
        &mut self,
        form: Option<FormId>,
        icon: Uuid,
        name: &str,
    ) -> Option<Result<(), &'static str>> {
        let form = self.icon_form(form?)?;
        let result = form.choice.new.rename(icon, name, Time::now())?;
        Some(result.map_err(|error| error.code()))
    }

    pub(super) fn show_icon_name(&self, window: &MainWindow) {
        let page = window.global::<IconRenaming>();
        let naming = self.icon_naming.as_ref();
        let shown = naming.and_then(|dialog| Some((dialog, self.tab(dialog.tab)?)));
        let Some((dialog, tab)) = shown else {
            // A closed dialog keeps nothing that was in it.
            if page.get_open() {
                page.set_open(false);
                page.set_name("".into());
                page.set_problem("".into());
                page.set_icon(ObjectIcon::default());
            }
            return;
        };
        let icon = IconRef {
            number: 0,
            custom: Some(dialog.icon),
        };
        let picker = dialog.form.and_then(|form| self.picker_of(form));
        page.set_icon(match picker {
            Some(picker) => picker.icon(icon, &tab.pictures),
            None => tab.pictures.icon(icon),
        });
        page.set_problem(dialog.problem.into());
        page.set_open(true);
    }
}
