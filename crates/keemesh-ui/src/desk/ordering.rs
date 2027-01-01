//! The order that the user gives to the entries of a group (KDBX-10, UI-15).
//! In the tree a drag can lead to another group as well, see `tree`.

use keemesh_core::model::Uuid;
use slint::ComponentHandle;

use super::{
    Desk, Handle, connect,
    convert::{index, place},
    tab::{Tab, TabId},
    view::{Content, TreeForm},
};
use crate::{
    generated::{Browser, MainWindow, Page},
    presenter::{
        drop_place::{ListPlace, is_in_recycle_bin, own_place, place_in_list},
        entries::Order,
        tree::{self, TreeOrder},
    },
};

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<Browser>();
        on_mark_in_list => |desk, row| desk.mark_in_list(row);
        on_drop_in_list => |desk| desk.drop_in_list();
        on_shift_entry => |desk, by, in_tree| desk.shift_entry(by, in_tree);
    }
}

impl Tab {
    /// Whether the user can change the order in a group.
    fn can_order(&self, group: Uuid) -> bool {
        let database = self.session.database();
        !self.session.is_read_only()
            && database.is_some_and(|database| !is_in_recycle_bin(database, group))
    }

    /// Whether the user can change the order of the list. One with entries of
    /// several groups has none of its own.
    pub(super) fn can_order_list(&self) -> bool {
        let view = &self.view;
        view.content == Content::Group && view.order == Order::Own && self.can_order(view.group)
    }

    /// The entry that is marked in the tree, if the user can move it up and
    /// down there.
    fn entry_to_order_in_tree(&self) -> Option<Uuid> {
        let row = self.view.tree.get(self.marked_row()?)?;
        let group = tree::around(self.session.database()?, row.uuid).pop()?;
        let can_order = self.view.tree_order == TreeOrder::Own && self.can_order(group);
        (!row.is_group() && can_order).then_some(row.uuid)
    }
}

impl Desk {
    /// The order of the tree in the settings.
    pub(super) fn tree_order(&self) -> TreeOrder {
        if self.config.settings.sort_tree_by_title {
            TreeOrder::ByTitle
        } else {
            TreeOrder::Own
        }
    }

    /// What the trees show. In the compact layout there is no list beside them,
    /// so the entries are in them in any case (UI-20).
    pub(super) fn tree_form(&self) -> TreeForm {
        match (self.config.settings.tree_entries, self.is_compact) {
            (true, _) => TreeForm::Whole,
            (false, false) => TreeForm::Groups,
            (false, true) => TreeForm::Inside,
        }
    }

    /// Lets the trees of all databases follow the settings and the layout.
    pub(super) fn apply_tree_settings(&mut self) {
        let (order, form) = (self.tree_order(), self.tree_form());
        for id in self.tabs.iter().map(|tab| tab.id).collect::<Vec<_>>() {
            self.with_view_of(id, |view, database, _, now| {
                if (view.tree_order, view.tree_form) != (order, form) {
                    (view.tree_order, view.tree_form) = (order, form);
                    // What is selected stays in view.
                    view.go_to_folder(view.group);
                    view.read_tree(database, now);
                }
            });
        }
    }

    /// What is dragged and where it falls at this gap of the list.
    fn list_place(&self, gap: usize) -> Option<(TabId, Uuid, ListPlace)> {
        let id = self.usable_tab()?;
        let tab = self.tab(id).filter(|tab| tab.can_order_list())?;
        let object = tab.view.dragged?;
        let place = place_in_list(&tab.view.entries, object, gap)?;
        Some((id, object, place))
    }

    /// Shows where something falls that is held over the list. `row` is how many
    /// rows are above the mouse, with the part of the one below it.
    fn mark_in_list(&mut self, row: f32) {
        // The nearest gap. Beside the list the number is negative.
        #[allow(clippy::cast_possible_truncation)]
        let gap = place(row.round() as i32).filter(|_| row >= 0.0);
        let place = gap.and_then(|gap| self.list_place(gap));
        let place = place.map(|(_, _, place)| place);
        self.with_view(|view, _, _, _| view.announced_in_list = place);
        let browser = self.window();
        let browser = browser.global::<Browser>();
        browser.set_list_gap(index(place.map(|place| place.gap)));
    }

    fn drop_in_list(&mut self) {
        let mut announced = None;
        self.with_view(|view, _, _, _| announced = view.announced_in_list.take());
        self.window().global::<Browser>().set_list_gap(index(None));
        // The list can have changed below the mouse. Nothing goes where the user
        // has not seen it.
        let target = announced.and_then(|place| self.list_place(place.gap));
        let target = target.filter(|(_, _, place)| Some(*place) == announced);
        if let Some((id, entry, place)) = target {
            self.put_entry(id, entry, place.position);
        }
    }

    /// Moves the selected entry of the list or of the tree up or down by so many
    /// places.
    fn shift_entry(&mut self, by: i32, in_tree: bool) {
        let target = self.usable_tab().and_then(|id| {
            let tab = self.tab(id).filter(|tab| tab.page() == Page::Main)?;
            let entry = if in_tree {
                tab.entry_to_order_in_tree()
            } else {
                tab.view.entry.filter(|_| tab.can_order_list())
            }?;
            let database = tab.session.database()?;
            let group = tree::around(database, entry).pop()?;
            let count = database.group(group)?.entries.len();
            let position = own_place(database, group, entry)?;
            let position = position.checked_add_signed(isize::try_from(by).ok()?)?;
            (position < count).then_some((id, entry, position))
        });
        if let Some((id, entry, position)) = target {
            self.put_entry(id, entry, position);
        }
    }

    /// Gives an entry this number among those of its group.
    fn put_entry(&mut self, id: TabId, entry: Uuid, position: usize) {
        let database = self.tab(id).and_then(|tab| tab.session.database());
        let group = database.and_then(|database| tree::around(database, entry).pop());
        if group.is_some_and(|group| self.move_to(id, entry, group, Some(position))) {
            self.reveal_entry(id, entry);
        }
    }
}
