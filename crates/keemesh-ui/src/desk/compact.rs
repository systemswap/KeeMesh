//! What only the compact layout has: the page of an entry, the search in the
//! bar and the menus (UI-20 to UI-27). And the change from one layout to the
//! other (UI-02).
//!
//! Which database is open, what is selected and what has been entered does
//! not depend on the layout. A change of the layout therefore loses nothing:
//! it only decides anew which page shows it.

use slint::ComponentHandle;

use super::{
    Desk, Handle, connect,
    convert::place,
    tab::{Tab, TabId},
    view::Content,
};
use crate::generated::{
    Browser, Compact, CompactMenu, MainWindow, MenuEntry, Metrics, Page, Shell,
};

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<Shell>();
        on_layout_changed => |desk, is_compact| desk.set_layout(is_compact);
    }
    connect! { handle, window.global::<Compact>();
        on_open_menu => |desk, menu| {
            if menu == CompactMenu::New {
                desk.select_folder();
            }
            desk.compact_menu = menu;
        };
        on_close_menu => |desk| desk.compact_menu = CompactMenu::None;
        on_open_match => |desk, index| desk.open_match(index);
        on_open_folder => |desk, index| desk.open_folder_of_way(index);
    }
}

impl Tab {
    /// Whether the list shows matches or the user is about to search. A filter
    /// that was chosen in the wide layout belongs to the search as well.
    pub(super) fn is_searching(&self) -> bool {
        self.view.is_search_open || self.view.content != Content::Group
    }

    /// Whether the page of an entry covers the list.
    pub(super) fn is_entry_open(&self) -> bool {
        self.view.is_entry_open && self.view.details.is_some()
    }
}

impl Desk {
    /// Changes the layout. The entry that is shown stays the one that is
    /// shown: beside the list, or as a page of its own.
    pub(super) fn set_layout(&mut self, is_compact: bool) {
        if self.is_compact == is_compact {
            return;
        }
        let window = self.window();
        self.keep_place(&window);
        self.is_compact = is_compact;
        window.global::<Metrics>().set_compact(is_compact);
        self.apply_tree_settings();
        // They belong to a field or a button that is somewhere else now.
        self.calendar = None;
        self.compact_menu = CompactMenu::None;
        for id in self.tabs.iter().map(|tab| tab.id).collect::<Vec<_>>() {
            let Some(tab) = self.tab_mut(id) else {
                continue;
            };
            let view = &mut tab.view;
            view.is_search_open = false;
            view.is_entry_open = is_compact && view.entry.is_some();
            // The page can show an entry that a filter no longer finds. The
            // list has to have it.
            let entry = view.entry.filter(|_| view.entry_place().is_none());
            if let Some(entry) = entry {
                self.reveal_entry(id, entry);
            }
        }
        self.restore_place(&window);
        if let Some(id) = self.usable_tab() {
            self.scroll_tree(id);
            self.scroll_list(id);
        }
    }

    /// Opens the page of an entry that is selected already.
    pub(super) fn open_entry_page(&mut self, id: TabId) {
        if let Some(tab) = self.tab_mut(id) {
            tab.view.is_entry_open = tab.view.entry.is_some();
        }
    }

    /// Goes back from the page of an entry to the list.
    pub(super) fn close_entry_page(&mut self, id: TabId) {
        self.with_view_of(id, |view, database, names, now| {
            view.is_entry_open = false;
            // The entry can have changed so that the filter no longer finds
            // it.
            if view.entry_place().is_none() {
                view.read_list(database, names, now);
            }
        });
    }

    /// Nothing has happened to the entry: its page stays.
    pub(super) fn reopen_entry_page(&mut self, id: TabId, had_page: bool) {
        if had_page {
            self.open_entry_page(id);
        }
    }

    fn open_match(&mut self, index: i32) {
        let Some(id) = self.usable_tab() else { return };
        let row = self.tab(id).zip(place(index));
        let entry = row.and_then(|(tab, index)| Some(tab.view.entries.get(index)?.uuid));
        if entry.is_some() && entry == self.tab(id).and_then(Tab::entry) {
            self.open_entry_page(id);
        }
    }

    /// Lets the bar become the field for the search, and the keyboard go into
    /// it.
    pub(super) fn open_search(&mut self, id: TabId) {
        self.forget_finished_change(id);
        if self.is_compact
            && let Some(tab) = self.tab_mut(id)
        {
            tab.view.is_search_open = true;
            tab.view.is_entry_open = false;
        }
        let window = self.window();
        let browser = window.global::<Browser>();
        browser.set_search_requests(browser.get_search_requests().wrapping_add(1));
    }

    /// Goes back from the matches to the tree, which is as it was.
    pub(super) fn close_search(&mut self, id: TabId) {
        self.show_content(id, Content::Group);
        if let Some(tab) = self.tab_mut(id) {
            tab.view.is_search_open = false;
        }
    }

    /// Whether the list of the entries is shown. In the compact layout the
    /// tree takes its place unless there are matches.
    pub(super) fn has_list(&self, tab: &Tab) -> bool {
        !self.is_compact || tab.view.content != Content::Group
    }

    /// Remembers where the lists stand, before another page is shown.
    pub(super) fn keep_place(&mut self, window: &MainWindow) {
        let (is_compact, page) = (self.is_compact, self.shown.page);
        let compact = window.global::<Compact>();
        if is_compact
            && page == Page::Main
            && let Some(tab) = self.shown.tab.and_then(|id| self.tab_mut(id))
            && tab.has_content()
        {
            tab.view.tree_y = compact.get_tree_y();
            tab.view.matches_y = compact.get_matches_y();
        }
    }

    /// Lets the lists stand where they were, before they are shown again.
    pub(super) fn restore_place(&self, window: &MainWindow) {
        if let Some(tab) = self.current_tab().and_then(|id| self.tab(id)) {
            let compact = window.global::<Compact>();
            compact.set_tree_y(tab.view.tree_y);
            compact.set_matches_y(tab.view.matches_y);
        }
    }

    /// The bar and its menu.
    pub(super) fn show_compact(&mut self, window: &MainWindow) {
        // What asks the user something is above the menu, which is no longer
        // of interest then.
        let is_covered = if self.compact_menu == CompactMenu::Icon {
            self.is_asking_above_dialog() || self.icon_menu().1.is_empty()
        } else {
            self.is_asking()
        };
        if is_covered {
            self.compact_menu = CompactMenu::None;
        }
        let compact = window.global::<Compact>();
        let tab = self.current_tab().and_then(|id| self.tab(id));
        compact.set_searching(self.is_compact && tab.is_some_and(Tab::is_searching));
        compact.set_can_go_back(self.is_compact && self.has_page_before());
        let way = tab.map(Tab::way_to_folder).unwrap_or_default();
        self.lists.way_to_folder.set(way);
        let (title, entries) = self.open_menu();
        compact.set_menu_title(title.into());
        self.lists.compact_menu.set(entries);
        compact.set_menu(self.compact_menu);
    }

    /// The name of what the open menu is about, and its rows.
    fn open_menu(&self) -> (String, Vec<MenuEntry>) {
        let id = self.current_tab();
        let name_of = |object| id.map_or_else(String::new, |id| self.name_of(id, object));
        let tab = id.and_then(|id| self.tab(id));
        match (self.compact_menu, tab) {
            (CompactMenu::Icon, _) => self.icon_menu(),
            (CompactMenu::Databases, _) => (String::new(), Self::way_to_databases()),
            (CompactMenu::More, Some(tab)) if self.page() == Page::Entry => {
                (String::new(), self.menu_of_page(tab))
            }
            (CompactMenu::More, _) => (String::new(), self.main_menu()),
            (CompactMenu::New, Some(tab)) => (name_of(tab.group_for_new()), Self::menu_for_new()),
            (CompactMenu::Group, Some(tab)) => (name_of(tab.view.group), self.group_menu(tab)),
            (CompactMenu::Entry, Some(tab)) => (
                tab.entry().map(name_of).unwrap_or_default(),
                self.entry_menu(tab),
            ),
            _ => (String::new(), Vec::new()),
        }
    }
}
