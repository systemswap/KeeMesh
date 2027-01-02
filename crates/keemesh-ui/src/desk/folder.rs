//! Going into a group and out of it again (UI-21). This is how the compact
//! layout shows a database if the groups do not unfold in place.

use keemesh_core::model::Uuid;
use slint::{ComponentHandle, SharedString};

use super::{
    Desk,
    convert::{line, place},
    tab::{Tab, TabId},
    view::TreeForm,
};
use crate::{
    generated::{Compact, MainWindow},
    presenter::tree,
};

impl Tab {
    /// Whether a group is shown from which a step back leads to the one around
    /// it.
    pub(super) fn is_in_folder(&self) -> bool {
        let root = self.session.database().map(|database| database.root.uuid);
        self.view.tree_form == TreeForm::Inside && root != Some(self.view.folder)
    }

    /// The names of the groups from the topmost one to the one that is shown.
    /// Nothing if that is the topmost one.
    pub(super) fn way_to_folder(&self) -> Vec<SharedString> {
        let database = self.session.database().filter(|_| self.is_in_folder());
        let way = database.map(|database| tree::path_to(database, self.view.folder));
        let way = way.into_iter().flatten();
        way.map(|group| line(group.name())).collect()
    }
}

impl Desk {
    pub(super) fn opens_folders(&self, id: TabId) -> bool {
        let tab = self.tab(id);
        tab.is_some_and(|tab| tab.view.tree_form == TreeForm::Inside)
    }

    /// Shows what is in the group of a row.
    pub(super) fn enter_folder(&mut self, id: TabId, index: i32) {
        let y = self.window().global::<Compact>().get_tree_y();
        self.with_view_of(id, |view, database, names, now| {
            let row = place(index).and_then(|index| view.tree.get(index));
            let Some(group) = row.filter(|row| row.is_group()).map(|row| row.uuid) else {
                return;
            };
            let mut before = std::mem::take(&mut view.folders_before);
            before.push((view.folder, y));
            view.go_to_folder(group);
            view.folders_before = before;
            view.show_group(group, database, names, now);
            view.read_tree(database, now);
        });
    }

    /// Shows the group around the one that is shown.
    pub(super) fn leave_folder(&mut self, id: TabId) {
        let tab = self.tab(id);
        let folder = tab.and_then(|tab| Some((tab.session.database()?, tab.view.folder)));
        let around = folder.and_then(|(database, folder)| tree::around(database, folder).pop());
        if let Some(around) = around {
            self.return_to_folder(id, around);
        }
    }

    /// Shows a group of the way to the one that is shown, by its number.
    pub(super) fn open_folder_of_way(&mut self, index: i32) {
        let Some(id) = self.usable_tab() else { return };
        let tab = self.tab(id).filter(|tab| tab.is_in_folder());
        let way = tab.and_then(|tab| {
            let way = tree::path_to(tab.session.database()?, tab.view.folder);
            Some(way.get(place(index)?)?.uuid)
        });
        if let Some(group) = way {
            self.return_to_folder(id, group);
        }
    }

    /// Shows a group through which the user has come, at the place where they
    /// have left it. The group in it from which they come is marked.
    fn return_to_folder(&mut self, id: TabId, group: Uuid) {
        self.with_view_of(id, |view, database, names, now| {
            let mut before = std::mem::take(&mut view.folders_before);
            let place = before.iter().rposition(|(folder, _)| *folder == group);
            let way = tree::path_to(database, view.folder);
            let mut below = way.iter().skip_while(|around| around.uuid != group);
            let left = below.nth(1).map_or(group, |inner| inner.uuid);
            view.go_to_folder(group);
            if let Some(place) = place {
                view.tree_y = before.get(place).map_or(0.0, |(_, y)| *y);
                before.truncate(place);
                view.folders_before = before;
            }
            view.show_group(left, database, names, now);
            view.read_tree(database, now);
        });
    }

    /// Something new that is asked for in the bar comes into the group that is
    /// shown, whatever is selected in it.
    pub(super) fn select_folder(&mut self) {
        let Some(id) = self.usable_tab() else { return };
        if self.opens_folders(id) {
            self.with_view_of(id, |view, database, names, now| {
                view.show_group(view.folder, database, names, now);
            });
        }
    }

    /// Lets the list stand where it belongs after another group has come. The
    /// rows are there already.
    pub(super) fn place_folder(&mut self, window: &MainWindow, id: TabId) {
        if let Some(tab) = self.tab_mut(id)
            && std::mem::take(&mut tab.view.has_tree_moved)
        {
            window.global::<Compact>().set_tree_y(tab.view.tree_y);
        }
    }
}
