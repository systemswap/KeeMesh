//! The dialog for another name of an icon (ICON-12, ICON-21).

use keemesh_core::{edit, model::Uuid};
use slint::ComponentHandle;

use super::{Desk, Handle, connect, dialogs::OpenDialog, tab::TabId};
use crate::{
    generated::{IconRenaming, MainWindow, ObjectIcon},
    presenter::{icon::IconRef, problem},
};

pub(super) struct IconNameDialog {
    pub(super) tab: TabId,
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
        on_edited => |desk, name| if let OpenDialog::IconName(dialog) = &mut desk.open_dialog {
            dialog.name = name.into();
            dialog.problem = "";
        };
        on_save => |desk| desk.save_icon_name();
        on_cancel => |desk| desk.close_dialog();
    }
}

impl Desk {
    pub(super) fn open_icon_name(&mut self, id: TabId, icon: Uuid) {
        let Some(name) = self.icon_name(id, icon) else {
            return;
        };
        let name = name.expose().to_owned();
        let window = self.window();
        window
            .global::<IconRenaming>()
            .set_name(name.as_str().into());
        self.open_dialog = OpenDialog::IconName(IconNameDialog {
            tab: id,
            icon,
            before: name.clone(),
            name,
            problem: "",
        });
    }

    pub(super) fn save_icon_name(&mut self) {
        let OpenDialog::IconName(dialog) = &self.open_dialog else {
            return;
        };
        let (id, icon) = (dialog.tab, dialog.icon);
        let name = dialog.name.trim().to_owned();
        let result = if name.is_empty() && dialog.is_changed() {
            Err(problem::NAME_MISSING)
        } else if dialog.is_changed() {
            self.change(id, |database, now| {
                edit::rename_icon(database, icon, &name, now)
            })
        } else {
            Ok(false)
        };
        match result {
            Ok(_) => self.open_dialog = OpenDialog::None,
            Err(code) => {
                if let OpenDialog::IconName(dialog) = &mut self.open_dialog {
                    dialog.problem = code;
                }
            }
        }
    }

    pub(super) fn show_icon_name(&self, window: &MainWindow) {
        let OpenDialog::IconName(dialog) = &self.open_dialog else {
            return;
        };
        let Some(tab) = self.tab(dialog.tab) else {
            return;
        };
        let page = window.global::<IconRenaming>();
        page.set_icon(tab.pictures.icon(IconRef {
            number: 0,
            custom: Some(dialog.icon),
        }));
        page.set_problem(dialog.problem.into());
    }

    pub(super) fn clear_icon_name(&self, window: &MainWindow) {
        let page = window.global::<IconRenaming>();
        page.set_name("".into());
        page.set_icon(ObjectIcon::default());
    }
}
