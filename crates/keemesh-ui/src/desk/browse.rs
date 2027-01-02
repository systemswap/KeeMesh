//! The list of the entries and what is selected in it (UI-10, UI-16).

use keemesh_core::model::{Database, Time, Uuid};
use slint::{ComponentHandle, Model};

use super::{
    Desk, Handle, connect,
    convert::{index, place},
    pictures::Pictures,
    switching::Wish,
    tab::TabId,
    view::{Content, View},
};
use crate::{
    generated::{self, Browser, Compact, EntryColumn, MainWindow, StandardIcons},
    presenter::{
        date::{self, DateForm},
        entries::{Column, EntryRow, Order},
        tree,
    },
    system::LocalTime,
};

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<Browser>();
        on_select_entry => |desk, index| desk.select_entry_at(index);
        on_show_expired => |desk| if let Some(id) = desk.usable_tab() {
            desk.turn_to(id, Wish::List(Content::Expired));
        };
        on_show_attached => |desk| if let Some(id) = desk.usable_tab() {
            desk.turn_to(id, Wish::List(Content::Attached));
        };
        on_search => |desk, text| desk.search(&text);
        on_sort => |desk, column| desk.sort(column);
        on_sizes_changed => |desk| desk.remember_window();
    }
}

impl Desk {
    /// The view of the database that is shown, with everything needed to
    /// change it.
    pub(super) fn with_view(&mut self, act: impl FnOnce(&mut View, &Database, &[&str], Time)) {
        let Some(id) = self.usable_tab() else { return };
        self.with_view_of(id, act);
    }

    pub(super) fn with_view_of(
        &mut self,
        id: TabId,
        act: impl FnOnce(&mut View, &Database, &[&str], Time),
    ) {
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
        self.point_out_similar_names(id);
        let Some(tab) = self.tab(id) else { return };
        let Some(database) = tab.session.database() else {
            return;
        };
        let view = View {
            // Never the numbers that the window has seen last.
            tree_revision: self.shown.tree + 1,
            list_revision: self.shown.list + 1,
            expanded: self.expanded_at_first(tab.session.path(), database),
            group: database.root.uuid,
            tree_order: self.tree_order(),
            tree_form: self.tree_form(),
            folder: database.root.uuid,
            ..View::default()
        };
        if let Some(tab) = self.tab_mut(id) {
            tab.view = view;
        }
        self.refresh(id);
    }

    /// Reads tree, list, details and history of a database anew after a
    /// change.
    pub(super) fn refresh(&mut self, id: TabId) {
        if let Some(tab) = self.tab_mut(id)
            && let Some(database) = tab.session.database()
        {
            tab.pictures.update(database);
        }
        self.icon_list.mark_outdated(id);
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

    /// Selects an entry in the list. If the list does not show it, the group
    /// of the entry is selected.
    pub(super) fn reveal_entry(&mut self, id: TabId, entry: Uuid) {
        self.with_view_of(id, |view, database, names, now| {
            let is_listed = view.entries.iter().any(|row| row.uuid == entry);
            // The user comes back to the page of the entry, and from there to
            // the matches.
            let is_open = view.is_entry_open && view.entry == Some(entry);
            if !is_listed
                && !is_open
                && let Some(group) = tree::around(database, entry).pop()
            {
                view.show_group(group, database, names, now);
            }
            view.select_entry(Some(entry), database, now);
        });
        self.show_in_tree(id, entry);
        self.scroll_list(id);
    }

    /// Selects a group, and opens the groups around it.
    pub(super) fn reveal_group(&mut self, id: TabId, group: Uuid) {
        self.select_group(id, group);
        self.show_in_tree(id, group);
    }

    /// Brings the selected entry into view.
    pub(super) fn scroll_list(&self, id: TabId) {
        if self.current_tab() == Some(id) {
            let row = self.tab(id).and_then(|tab| tab.view.entry_place());
            let window = self.window();
            let browser = window.global::<Browser>();
            browser.set_entry_to_show(index(row));
            browser.set_entry_requests(browser.get_entry_requests().wrapping_add(1));
        }
    }

    fn select_entry_at(&mut self, index: i32) {
        let Some(id) = self.usable_tab() else { return };
        self.with_view_of(id, |view, database, _, now| {
            let row = place(index).and_then(|index| view.entries.get(index));
            let entry = row.map(|row| row.uuid);
            view.select_entry(entry, database, now);
        });
        self.scroll_tree(id);
    }

    /// Lets the list show something else.
    pub(super) fn show_content(&mut self, id: TabId, content: Content) {
        self.with_view_of(id, |view, database, names, now| {
            if view.content != content {
                view.turn_to(content, database, names, now);
            }
        });
    }

    /// Searches while the user types.
    fn search(&mut self, text: &str) {
        let window = self.window();
        window.global::<Browser>().set_search_text(text.into());
        let Some(id) = self.usable_tab() else { return };
        self.forget_finished_change(id);
        let content = Content::for_search(text);
        // A blank asks for nothing new. It must not close an editor.
        if self.tab(id).is_some_and(|tab| tab.view.content != content) {
            self.turn_to(id, Wish::List(content));
        }
    }

    fn sort(&mut self, column: EntryColumn) {
        let column = match column {
            EntryColumn::Title => Column::Title,
            EntryColumn::Address => Column::Address,
            EntryColumn::Modified => Column::Modified,
        };
        self.with_view(|view, database, names, now| {
            view.order = view.order.after_click(column);
            view.read_list(database, names, now);
        });
    }

    pub(super) fn show_list(&mut self, window: &MainWindow) {
        let Some(id) = self.current_tab() else { return };
        let form = self.date_form();
        let browser = window.global::<Browser>();
        let Some(tab) = self.tab(id) else { return };
        if tab.session.database().is_none() {
            return;
        }
        let has_details = window.global::<generated::Details>().get_has_entry();
        if !self.has_list(tab) {
            if self.shown.list != 0 || has_details {
                self.clear_list(window);
            }
            return;
        }
        let view = &tab.view;
        let revision = view.list_revision;
        // The mark counts the rows, so the rows come first.
        if self.shown.list != revision {
            let local = self.local_time.as_ref();
            let rows = view.entries.iter();
            let rows = rows.map(|row| entry_row(row, &tab.pictures, form, local));
            self.lists.entries.set(rows.collect());
            self.show_search_text();
            if self.is_compact && tab.view.are_matches_new {
                window.global::<Compact>().set_matches_y(0.0);
            }
        }
        browser.set_current_entry(index(view.entry_place()));
        browser.set_own_order(view.order == Order::Own);
        if let Order::By {
            column,
            is_descending,
        } = view.order
        {
            browser.set_sorted_by(match column {
                Column::Title => EntryColumn::Title,
                Column::Address => EntryColumn::Address,
                Column::Modified => EntryColumn::Modified,
            });
            browser.set_descending(is_descending);
        }
        browser.set_can_order(tab.can_order_list());
        self.shown.list = revision;
        if let Some(tab) = self.tab_mut(id) {
            tab.view.are_matches_new = false;
        }
        if !self.is_compact {
            self.show_details(window, id);
        } else if has_details {
            self.clear_details(window);
        }
    }

    pub(super) fn clear_list(&mut self, window: &MainWindow) {
        self.lists.entries.set(Vec::new());
        self.shown.list = 0;
        self.clear_entry_page(window);
    }

    /// Removes the details and hides again what was shown of them.
    pub(super) fn clear_entry_page(&mut self, window: &MainWindow) {
        self.clear_details(window);
        // What was shown is hidden when the user comes back (SEC-30).
        for tab in &mut self.tabs {
            tab.view.revealed.clear();
        }
    }
}

fn entry_row(
    row: &EntryRow,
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
        icon: pictures.icon(row.icon),
        expired: row.is_expired,
        attached: row.has_attachments,
        merged: row.is_merged,
    }
}
