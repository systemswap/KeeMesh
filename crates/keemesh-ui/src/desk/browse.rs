//! The main view: tree, list and what is selected in them (UI-10, UI-15,
//! UI-16).

use std::collections::BTreeSet;

use keemesh_core::{
    edit,
    model::{Database, Time, Uuid},
};
use keemesh_platform::Moment;
use slint::{ComponentHandle, Model};

use super::{
    Desk, Handle, connect,
    convert::{Pictures, group_row, index, int, place},
    tab::TabId,
};
use crate::{
    generated::{self, Browser, EntryColumn, ListContent, MainWindow, StandardIcons, TreeMove},
    presenter::{
        self,
        date::{self, DateForm},
        details::{self, Details},
        entries::{self, Column, EntryRow, Order},
        groups::{self, GroupRow, Outcome, Step},
    },
    system::LocalTime,
};

/// What the list shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) enum Content {
    /// The entries of the selected group.
    #[default]
    Group,
    Expired,
    /// The entries that match this text.
    Search(String),
}

/// What is dragged with the mouse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dragged {
    Group(Uuid),
    Entry(Uuid),
}

/// The tree, the list and the details of a database.
pub(super) struct View {
    /// Changes with everything that the tree or the list shows, so that the
    /// window gets the rows only then.
    revision: u64,
    pub(super) expanded: BTreeSet<Uuid>,
    groups: Vec<GroupRow>,
    pub(super) group: Uuid,
    content: Content,
    entries: Vec<EntryRow>,
    pub(super) entry: Option<Uuid>,
    order: Order,
    pub(super) details: Option<Details>,
    pub(super) revealed: details::Revealed,
    expired_count: usize,
    dragged: Option<Dragged>,
    /// When the file was looked at for the last time (DB-09).
    pub(super) looked_at: Option<Moment>,
    /// The minute for which it is known what has expired.
    minute: i64,
}

impl Default for View {
    /// For a locked database: nothing.
    fn default() -> Self {
        Self {
            revision: 0,
            expanded: BTreeSet::new(),
            groups: Vec::new(),
            group: Uuid::ZERO,
            content: Content::default(),
            entries: Vec::new(),
            entry: None,
            order: Order::default(),
            details: None,
            revealed: details::Revealed::new(),
            expired_count: 0,
            dragged: None,
            looked_at: None,
            minute: 0,
        }
    }
}

impl View {
    /// Reads everything anew from the database. What was selected stays
    /// selected if it is still there.
    fn refresh(&mut self, database: &Database, icon_names: &[&str], now: Time) {
        if database.group(self.group).is_none() {
            self.group = database.root.uuid;
        }
        self.groups = groups::visible(database, &self.expanded, now);
        // An error is a lack of memory or a search that cannot be used. The
        // list is empty then, and the next change reads it again.
        self.expired_count = entries::count_expired(database, now).unwrap_or(0);
        let order = self.order;
        let rows = match &self.content {
            Content::Group => {
                let group = database.group(self.group).unwrap_or(&database.root);
                entries::of_group(database, group, now, order)
            }
            Content::Expired => entries::of_expired(database, now, order),
            Content::Search(text) => entries::of_search(database, text, icon_names, now, order)
                .map(Option::unwrap_or_default),
        };
        let before = self
            .entries
            .iter()
            .position(|row| Some(row.uuid) == self.entry);
        self.entries = rows.unwrap_or_default();
        let is_there = |uuid: Uuid| self.entries.iter().any(|row| row.uuid == uuid);
        if !self.entry.is_some_and(is_there) {
            // The neighbour of an entry that has gone, so that the keyboard
            // can go on from there.
            let last = self.entries.len().checked_sub(1);
            let near = before.zip(last).map(|(before, last)| before.min(last));
            let near = near.and_then(|near| self.entries.get(near));
            self.entry = near.map(|row| row.uuid);
            self.revealed.clear();
        }
        self.refresh_details(database, now);
        self.minute = now.seconds().div_euclid(60);
        self.revision += 1;
    }

    /// Reads the details of the selected entry anew.
    fn refresh_details(&mut self, database: &Database, now: Time) {
        let entry = self.entry.and_then(|entry| database.entry(entry));
        self.details = entry.and_then(|entry| Details::of(database, entry, now).ok());
    }

    fn select_entry(&mut self, entry: Option<Uuid>, database: &Database, now: Time) {
        if self.entry != entry {
            self.entry = entry;
            // What was shown is hidden again (SEC-30).
            self.revealed.clear();
            self.refresh_details(database, now);
        }
    }

    fn group_place(&self) -> Option<usize> {
        self.groups.iter().position(|row| row.uuid == self.group)
    }

    fn entry_place(&self) -> Option<usize> {
        self.entries
            .iter()
            .position(|row| Some(row.uuid) == self.entry)
    }
}

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<Browser>();
        on_select_group => |desk, index| desk.select_group_at(index);
        on_toggle_group => |desk, index| desk.toggle_group(index);
        on_navigate_groups => |desk, step, page| desk.navigate_groups(step, page);
        on_select_entry => |desk, index| desk.select_entry_at(index);
        on_show_expired => |desk| desk.show_list(Content::Expired);
        on_search => |desk, text| desk.search(&text);
        on_sort => |desk, column| desk.sort(column);
        on_sizes_changed => |desk| desk.remember_window();
        on_drag_group => |desk, index| desk.drag_group(index);
        on_drag_entry => |desk, index| desk.drag_entry(index);
        on_accepts_drop => |desk, index| desk.accepts_drop(index);
        on_drop_on => |desk, index| desk.drop_on(index);
    }
}

impl Desk {
    /// The view of the database that is shown, with everything needed to
    /// change it.
    fn with_view(&mut self, act: impl FnOnce(&mut View, &Database, &[&str], Time)) {
        let Some(id) = self.usable_tab() else { return };
        self.with_view_of(id, act);
    }

    fn with_view_of(&mut self, id: TabId, act: impl FnOnce(&mut View, &Database, &[&str], Time)) {
        let names = self.icon_names();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let Some(tab) = self.tab_mut(id) else { return };
        if let Some(database) = tab.session.database() {
            act(&mut tab.view, database, &names, Time::now());
        }
    }

    /// The names of the built-in icons in the language of the user. A search
    /// can ask for them.
    fn icon_names(&self) -> Vec<String> {
        let names = self.window().global::<StandardIcons>().get_names();
        names.iter().map(String::from).collect()
    }

    /// Shows a database for the first time after unlocking.
    pub(super) fn start_browsing(&mut self, id: TabId) {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else {
            return;
        };
        let Some(database) = tab.session.database() else {
            return;
        };
        // The state of this device wins over the one in the file (UI-15).
        let own = self.config.expanded_groups(tab.session.path());
        let expanded = own
            .cloned()
            .unwrap_or_else(|| groups::expanded_in_file(database));
        tab.view = View {
            // Never the number that the window has seen last.
            revision: self.shown.view + 1,
            expanded,
            group: database.root.uuid,
            ..View::default()
        };
        self.refresh(id);
    }

    /// Reads tree, list, details and history of a database anew after a
    /// change.
    pub(super) fn refresh(&mut self, id: TabId) {
        self.with_view_of(id, View::refresh);
        self.refresh_history(id);
    }

    /// Looks once a minute whether something has expired.
    pub(super) fn expire(&mut self, now: Time) {
        let minute = now.seconds().div_euclid(60);
        let is_old = |tab: &&super::Tab| tab.has_content() && tab.view.minute != minute;
        let old: Vec<TabId> = self.tabs.iter().filter(is_old).map(|tab| tab.id).collect();
        for id in old {
            self.with_view_of(id, View::refresh);
        }
    }

    fn select_group_at(&mut self, index: i32) {
        let window = self.window();
        self.with_view(|view, database, names, now| {
            if let Some(row) = place(index).and_then(|index| view.groups.get(index)) {
                view.group = row.uuid;
                view.content = Content::Group;
                view.entry = None;
                view.revealed.clear();
                window.global::<Browser>().set_search_text("".into());
                view.refresh(database, names, now);
            }
        });
    }

    fn toggle_group(&mut self, index: i32) {
        self.with_view(|view, database, names, now| {
            let Some(row) = place(index).and_then(|index| view.groups.get(index)) else {
                return;
            };
            let uuid = row.uuid;
            if !view.expanded.remove(&uuid) {
                view.expanded.insert(uuid);
            } else if groups::is_inside(database, view.group, uuid) && view.group != uuid {
                // The selected group would not be visible any more.
                view.group = uuid;
                if view.content == Content::Group {
                    view.entry = None;
                }
            }
            view.refresh(database, names, now);
        });
        self.remember_tree();
    }

    /// Opens the groups around `group` and selects it.
    pub(super) fn reveal_group(&mut self, id: TabId, group: Uuid) {
        self.with_view_of(id, |view, database, names, now| {
            view.expanded.extend(groups::above(database, group));
            view.group = group;
            view.content = Content::Group;
            view.entry = None;
            view.refresh(database, names, now);
        });
        let place = self.tab(id).and_then(|tab| tab.view.group_place());
        let window = self.window();
        let browser = window.global::<Browser>();
        browser.set_group_to_show(index(place));
        browser.set_group_requests(browser.get_group_requests().wrapping_add(1));
        self.remember_tree();
    }

    /// Selects an entry in the list. If the list does not show it, the group
    /// of the entry is selected.
    pub(super) fn reveal_entry(&mut self, id: TabId, entry: Uuid) {
        let Some(tab) = self.tab(id) else { return };
        if !tab.view.entries.iter().any(|row| row.uuid == entry) {
            let Some(database) = tab.session.database() else {
                return;
            };
            let path = presenter::path_to_entry(database, entry);
            let Some(group) = path.last().map(|group| group.uuid) else {
                return;
            };
            self.reveal_group(id, group);
        }
        self.with_view_of(id, |view, database, _, now| {
            view.select_entry(Some(entry), database, now);
        });
        let place = self.tab(id).and_then(|tab| tab.view.entry_place());
        let window = self.window();
        let browser = window.global::<Browser>();
        browser.set_entry_to_show(index(place));
        browser.set_entry_requests(browser.get_entry_requests().wrapping_add(1));
    }

    /// Remembers which groups are open. This is not a change to the database
    /// (UI-15).
    fn remember_tree(&mut self) {
        if let Some(tab) = self.current_tab().and_then(|id| self.tab(id)) {
            let (path, expanded) = (tab.session.path().to_owned(), tab.view.expanded.clone());
            self.config.set_expanded_groups(&path, expanded);
            self.save_config();
        }
    }

    fn navigate_groups(&mut self, step: TreeMove, page: i32) -> i32 {
        let Some(tab) = self.usable_tab().and_then(|id| self.tab(id)) else {
            return -1;
        };
        match groups::step(
            &tab.view.groups,
            tab.view.group_place(),
            tree_step(step, page),
        ) {
            Outcome::Select(row) => self.select_group_at(int(row)),
            Outcome::Toggle(row) => self.toggle_group(int(row)),
        }
        let tab = self.current_tab().and_then(|id| self.tab(id));
        index(tab.and_then(|tab| tab.view.group_place()))
    }

    fn select_entry_at(&mut self, index: i32) {
        self.with_view(|view, database, _, now| {
            let row = place(index).and_then(|index| view.entries.get(index));
            let entry = row.map(|row| row.uuid);
            view.select_entry(entry, database, now);
        });
    }

    fn show_list(&mut self, content: Content) {
        self.with_view(|view, database, names, now| {
            if view.content != content {
                view.content = content;
                view.entry = None;
                view.revealed.clear();
                view.refresh(database, names, now);
            }
        });
    }

    /// Searches while the user types. Without a text the group comes back.
    fn search(&mut self, text: &str) {
        self.window()
            .global::<Browser>()
            .set_search_text(text.into());
        self.show_list(if text.trim().is_empty() {
            Content::Group
        } else {
            Content::Search(text.to_owned())
        });
    }

    fn sort(&mut self, column: EntryColumn) {
        let column = match column {
            EntryColumn::Title => Column::Title,
            EntryColumn::Address => Column::Address,
            EntryColumn::Modified => Column::Modified,
        };
        self.with_view(|view, database, names, now| {
            view.order = view.order.after_click(column);
            view.refresh(database, names, now);
        });
    }

    fn drag_group(&mut self, index: i32) {
        self.drag(|view| {
            let row = view.groups.get(place(index)?)?;
            Some((Dragged::Group(row.uuid), row.name.clone()))
        });
    }

    fn drag_entry(&mut self, index: i32) {
        self.drag(|view| {
            let row = view.entries.get(place(index)?)?;
            Some((Dragged::Entry(row.uuid), row.title.clone()))
        });
    }

    fn drag(&mut self, find: impl FnOnce(&View) -> Option<(Dragged, String)>) {
        let window = self.window();
        self.with_view(|view, _, _, _| {
            let found = find(view);
            view.dragged = found.as_ref().map(|(dragged, _)| *dragged);
            let name = found.map(|(_, name)| name).unwrap_or_default();
            window.global::<Browser>().set_dragged_name(name.into());
        });
    }

    /// The object and the group for a drop on a row of the tree, if it can be
    /// moved there.
    fn drop_target(&self, index: i32) -> Option<(Uuid, Uuid)> {
        let tab = self.tab(self.usable_tab()?)?;
        let database = tab.session.database()?;
        let target = tab.view.groups.get(place(index)?)?.uuid;
        let object = match tab.view.dragged? {
            Dragged::Group(object) | Dragged::Entry(object) => object,
        };
        let is_possible =
            !tab.session.is_read_only() && groups::can_move_to(database, object, target);
        is_possible.then_some((object, target))
    }

    fn accepts_drop(&self, index: i32) -> bool {
        self.drop_target(index).is_some()
    }

    fn drop_on(&mut self, index: i32) {
        let target = self.drop_target(index);
        let Some(id) = self.usable_tab() else { return };
        if let Some(tab) = self.tab_mut(id) {
            tab.view.dragged = None;
        }
        if let Some((object, group)) = target {
            self.move_to(id, object, group);
        }
    }

    /// Moves a group or an entry.
    pub(super) fn move_to(&mut self, id: TabId, object: Uuid, group: Uuid) {
        let result = self.change(id, |database, now| {
            edit::move_to(database, object, group, None, now)
        });
        self.report(id, result);
    }

    pub(super) fn show_browser(&mut self, window: &MainWindow) {
        let Some(id) = self.current_tab() else { return };
        let form = self.date_form();
        let browser = window.global::<Browser>();
        let Some(tab) = self.tab(id) else { return };
        let Some(database) = tab.session.database() else {
            return;
        };
        let view = &tab.view;
        let revision = view.revision;
        // The marks count the rows, so the rows come first.
        if self.shown.view != revision {
            let pictures = &tab.pictures;
            let groups = view
                .groups
                .iter()
                .map(|row| group_row(row, database, pictures));
            self.lists.groups.set(groups.collect());
            let local = self.local_time.as_ref();
            let rows = view.entries.iter();
            let rows = rows.map(|row| entry_row(row, database, pictures, form, local));
            self.lists.entries.set(rows.collect());
            let text = match &view.content {
                Content::Search(text) => text.as_str(),
                _ => "",
            };
            browser.set_search_text(text.into());
        }
        browser.set_current_group(index(view.group_place()));
        browser.set_current_entry(index(view.entry_place()));
        browser.set_content(match view.content {
            Content::Group => ListContent::Group,
            Content::Expired => ListContent::Expired,
            Content::Search(_) => ListContent::Search,
        });
        browser.set_expired_count(int(view.expired_count));
        browser.set_sorted_by(match view.order.column {
            Column::Title => EntryColumn::Title,
            Column::Address => EntryColumn::Address,
            Column::Modified => EntryColumn::Modified,
        });
        browser.set_descending(view.order.is_descending);
        browser.set_read_only(tab.session.is_read_only());
        self.show_menus(id);
        self.show_details(window, id);
        self.shown.view = revision;
    }

    pub(super) fn clear_browser(&mut self, window: &MainWindow) {
        let browser = window.global::<Browser>();
        self.lists.groups.set(Vec::new());
        self.lists.entries.set(Vec::new());
        browser.set_search_text("".into());
        browser.set_dragged_name("".into());
        browser.set_expired_count(0);
        self.shown.view = 0;
        self.clear_details(window);
        // What was shown is hidden when the user comes back (SEC-30).
        for tab in &mut self.tabs {
            tab.view.revealed.clear();
        }
    }
}

pub(super) fn tree_step(step: TreeMove, page: i32) -> Step {
    let page = place(page).unwrap_or(1).max(1);
    match step {
        TreeMove::Up => Step::Up,
        TreeMove::Down => Step::Down,
        TreeMove::PageUp => Step::PageUp(page),
        TreeMove::PageDown => Step::PageDown(page),
        TreeMove::Home => Step::Home,
        TreeMove::End => Step::End,
        TreeMove::Collapse => Step::Collapse,
        TreeMove::Expand => Step::Expand,
    }
}

fn entry_row(
    row: &EntryRow,
    database: &Database,
    pictures: &Pictures,
    form: DateForm,
    local: &dyn LocalTime,
) -> generated::EntryRow {
    let modified = row
        .modified
        .map(|time| date::moment_text(time, form, local));
    generated::EntryRow {
        title: row.title.as_str().into(),
        user_name: row.user_name.as_str().into(),
        address: row.address.as_str().into(),
        path: row.path.as_str().into(),
        modified: modified.unwrap_or_default().into(),
        icon: pictures.icon(row.icon, database),
        expired: row.is_expired,
        merged: row.is_merged,
    }
}
