//! Chooses the group that something is moved to (UI-15).

use std::collections::BTreeSet;

use keemesh_core::model::{Database, Time, Uuid};
use slint::ComponentHandle;

use super::{
    Desk, Handle,
    browse::tree_step,
    connect,
    convert::{group_row, index, place},
    dialogs::OpenDialog,
    tab::TabId,
};
use crate::{
    generated::{MainWindow, TargetGroup, TreeMove},
    presenter::{
        groups::{self, GroupRow, Outcome},
        path_to_entry,
    },
};

/// The dialog with a tree of its own.
pub(super) struct TargetDialog {
    pub(super) tab: TabId,
    /// The group or the entry that is moved.
    object: Uuid,
    expanded: BTreeSet<Uuid>,
    groups: Vec<GroupRow>,
    group: Uuid,
}

impl TargetDialog {
    fn place(&self) -> Option<usize> {
        self.groups.iter().position(|row| row.uuid == self.group)
    }

    fn refresh(&mut self, database: &Database) {
        self.groups = groups::visible(database, &self.expanded, Time::now());
    }

    fn select(&mut self, index: usize) {
        if let Some(row) = self.groups.get(index) {
            self.group = row.uuid;
        }
    }

    fn toggle(&mut self, index: usize, database: &Database) {
        let Some(uuid) = self.groups.get(index).map(|row| row.uuid) else {
            return;
        };
        if !self.expanded.remove(&uuid) {
            self.expanded.insert(uuid);
        } else if groups::is_inside(database, self.group, uuid) {
            self.group = uuid;
        }
        self.refresh(database);
    }
}

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<TargetGroup>();
        on_select => |desk, index| desk.with_target(|dialog, _| {
            if let Some(index) = place(index) {
                dialog.select(index);
            }
        });
        on_toggle => |desk, index| desk.with_target(|dialog, database| {
            if let Some(index) = place(index) {
                dialog.toggle(index, database);
            }
        });
        on_navigate => |desk, step, page| desk.step_target(step, page);
        on_move => |desk| desk.move_to_target();
        on_cancel => |desk| desk.close_dialog();
    }
}

impl Desk {
    fn with_target(&mut self, act: impl FnOnce(&mut TargetDialog, &Database)) {
        let OpenDialog::Target(dialog) = &mut self.open_dialog else {
            return;
        };
        let tab = self.tabs.iter().find(|tab| tab.id == dialog.tab);
        if let Some(database) = tab.and_then(|tab| tab.session.database()) {
            act(dialog, database);
        }
    }

    pub(super) fn choose_target(&mut self, id: TabId, object: Uuid) {
        let Some(tab) = self.tab(id) else { return };
        let Some(database) = tab.session.database() else {
            return;
        };
        let around = if database.group(object).is_some() {
            groups::above(database, object).last().copied()
        } else {
            path_to_entry(database, object)
                .last()
                .map(|group| group.uuid)
        };
        // The topmost group stays where it is.
        let Some(group) = around else { return };
        let mut expanded = tab.view.expanded.clone();
        expanded.extend(groups::above(database, group));
        let mut dialog = TargetDialog {
            tab: id,
            object,
            expanded,
            groups: Vec::new(),
            group,
        };
        dialog.refresh(database);
        self.open_dialog = OpenDialog::Target(dialog);
    }

    fn step_target(&mut self, step: TreeMove, page: i32) -> i32 {
        let mut selected = -1;
        self.with_target(|dialog, database| {
            match groups::step(&dialog.groups, dialog.place(), tree_step(step, page)) {
                Outcome::Select(row) => dialog.select(row),
                Outcome::Toggle(row) => dialog.toggle(row, database),
            }
            selected = index(dialog.place());
        });
        selected
    }

    fn move_to_target(&mut self) {
        let mut target = None;
        self.with_target(|dialog, database| {
            if groups::can_move_to(database, dialog.object, dialog.group) {
                target = Some((dialog.tab, dialog.object, dialog.group));
            }
        });
        if let Some((id, object, group)) = target {
            self.open_dialog = OpenDialog::None;
            self.move_to(id, object, group);
        }
    }

    pub(super) fn show_target(&self, window: &MainWindow) {
        let OpenDialog::Target(dialog) = &self.open_dialog else {
            return;
        };
        let Some(tab) = self.tab(dialog.tab) else {
            return;
        };
        let Some(database) = tab.session.database() else {
            return;
        };
        let page = window.global::<TargetGroup>();
        let rows = dialog
            .groups
            .iter()
            .map(|row| group_row(row, database, &tab.pictures));
        self.lists.target_groups.set(rows.collect());
        page.set_object(self.name_of(dialog.tab, dialog.object).into());
        page.set_current(index(dialog.place()));
        page.set_possible(groups::can_move_to(database, dialog.object, dialog.group));
    }

    pub(super) fn clear_target(&self, window: &MainWindow) {
        self.lists.target_groups.set(Vec::new());
        window.global::<TargetGroup>().set_object("".into());
    }
}
