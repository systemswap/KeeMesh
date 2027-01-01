//! The tree beside the list and the editor (UI-15).

use std::collections::BTreeSet;

use keemesh_core::{
    edit,
    model::{Database, Uuid},
};
use slint::ComponentHandle;

use super::{
    Desk, Handle, connect,
    convert::{index, int, place, tree_row},
    switching::Wish,
    tab::TabId,
    view::{Content, TreeForm, View},
};
use crate::{
    generated::{Browser, Command, DropMark, ListContent, MainWindow, Page, StrongLine, TreeMove},
    presenter::{
        drop_place::{DropPlace, Pointer, drop_place},
        tree::{self, Outcome, Step},
        tree_lines::{self, Highlight},
    },
};

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<Browser>();
        on_select_row => |desk, index| desk.select_row(index);
        on_open_row => |desk, index| desk.open_row(index);
        on_toggle_row => |desk, index| desk.toggle_row(index);
        on_navigate_tree => |desk, step, page| desk.navigate_tree(step, page);
        on_drag_row => |desk, index| desk.drag(|view| {
            let row = view.tree.get(place(index)?)?;
            Some((row.uuid, row.title.clone()))
        });
        on_drag_entry => |desk, index| desk.drag(|view| {
            let row = view.entries.get(place(index)?)?;
            Some((row.uuid, row.title.clone()))
        });
        on_mark_drop => |desk, row, part, level| desk.mark_drop(row, part, level);
        on_drop_at => |desk, row, part, level| desk.drop_at(row, part, level);
    }
}

impl Desk {
    /// The groups that are open when a database is shown for the first time.
    /// The state of this device wins over the one in the file (UI-15).
    pub(super) fn expanded_at_first(
        &self,
        path: &std::path::Path,
        database: &Database,
    ) -> BTreeSet<Uuid> {
        let own = self.config.expanded_groups(path);
        own.cloned()
            .unwrap_or_else(|| tree::expanded_in_file(database))
    }

    fn select_row(&mut self, index: i32) {
        let Some(id) = self.usable_tab() else { return };
        let row = self.tab(id).zip(place(index));
        let row = row.and_then(|(tab, index)| tab.view.tree.get(index));
        let Some(row) = row else { return };
        let wish = if row.is_group() {
            Wish::Group(row.uuid)
        } else {
            Wish::Entry(row.uuid)
        };
        self.turn_to(id, wish);
    }

    /// Opens the editor for an entry of the tree, or its page in the compact
    /// layout.
    fn open_row(&mut self, index: i32) {
        self.select_row(index);
        let Some(tab) = self.usable_tab().and_then(|id| self.tab(id)) else {
            return;
        };
        let row = place(index).and_then(|index| tab.view.tree.get(index));
        // If the user has to decide about another entry first, nothing is open
        // yet.
        if tab.page() == Page::Main && row.is_some_and(|row| Some(row.uuid) == tab.entry()) {
            if self.is_compact {
                self.open_entry_page(tab.id);
            } else {
                self.run(Command::EditEntry);
            }
        }
    }

    /// Shows the entries of a group in the list.
    pub(super) fn select_group(&mut self, id: TabId, group: Uuid) {
        self.with_view_of(id, |view, database, names, now| {
            view.show_group(group, database, names, now);
        });
    }

    /// Shows an entry in the list of its group.
    pub(super) fn select_in_tree(&mut self, id: TabId, entry: Uuid) {
        self.with_view_of(id, |view, database, names, now| {
            let Some(group) = tree::around(database, entry).pop() else {
                return;
            };
            if view.group != group || view.content != Content::Group {
                view.show_group(group, database, names, now);
            }
            view.select_entry(Some(entry), database, now);
        });
        self.scroll_list(id);
    }

    fn toggle_row(&mut self, index: i32) {
        let Some(id) = self.usable_tab() else { return };
        if self.opens_folders(id) {
            self.enter_folder(id, index);
            return;
        }
        let is_browsing = self.tab(id).is_some_and(|tab| tab.page() == Page::Main);
        self.with_view_of(id, |view, database, names, now| {
            let row = place(index).and_then(|index| view.tree.get(index));
            let Some(group) = row.filter(|row| row.is_group()).map(|row| row.uuid) else {
                return;
            };
            if !view.expanded.remove(&group) {
                view.expanded.insert(group);
            } else if is_browsing
                && view.group != group
                && tree::is_inside(database, view.group, group)
            {
                // The selected group would not be visible any more.
                view.group = group;
                if view.content == Content::Group {
                    view.turn_to(Content::Group, database, names, now);
                }
            }
            view.read_tree(database, now);
        });
        self.remember_tree(id);
    }

    /// Opens the groups around a group or an entry and brings it into view.
    pub(super) fn show_in_tree(&mut self, id: TabId, object: Uuid) {
        let mut has_opened = false;
        self.with_view_of(id, |view, database, _, now| {
            let mut around = tree::around(database, object);
            if view.tree_form == TreeForm::Inside {
                // The topmost group is in no other one.
                view.go_to_folder(around.pop().unwrap_or(object));
                view.read_tree(database, now);
                return;
            }
            if view.tree_form == TreeForm::Groups && database.entry(object).is_some() {
                // Its group stands for it and does not have to be open.
                around.pop();
            }
            has_opened = !around.iter().all(|group| view.expanded.contains(group));
            if has_opened {
                view.expanded.extend(around);
                view.read_tree(database, now);
            }
        });
        if has_opened {
            self.remember_tree(id);
        }
        self.scroll_tree(id);
    }

    /// Brings the marked row into view.
    pub(super) fn scroll_tree(&self, id: TabId) {
        // Behind the matches of the compact layout the tree stays where it is.
        let has_tree = |tab: &&super::Tab| !self.is_compact || tab.view.content == Content::Group;
        let tab = self.tab(id).filter(has_tree);
        if let Some(tab) = tab.filter(|_| self.current_tab() == Some(id)) {
            let row = tab.marked_row();
            let window = self.window();
            let browser = window.global::<Browser>();
            browser.set_row_to_show(index(row));
            browser.set_row_requests(browser.get_row_requests().wrapping_add(1));
        }
    }

    /// Remembers which groups are open. This is not a change to the database
    /// (UI-15).
    fn remember_tree(&mut self, id: TabId) {
        if let Some(tab) = self.tab(id) {
            let (path, expanded) = (tab.session.path().to_owned(), tab.view.expanded.clone());
            self.config.set_expanded_groups(&path, expanded);
            self.save_config();
        }
    }

    fn navigate_tree(&mut self, step: TreeMove, page: i32) -> i32 {
        let Some(id) = self.usable_tab() else {
            return -1;
        };
        let Some(tab) = self.tab(id) else { return -1 };
        match tree::step(&tab.view.tree, tab.marked_row(), tree_step(step, page)) {
            Outcome::Select(row) => self.select_row(int(row)),
            Outcome::Toggle(row) => self.toggle_row(int(row)),
        }
        index(self.tab(id).and_then(super::Tab::marked_row))
    }

    fn drag(&mut self, find: impl FnOnce(&View) -> Option<(Uuid, String)>) {
        let window = self.window();
        self.with_view(|view, _, _, _| {
            let (object, name) = find(view).unzip();
            view.dragged = object;
            window
                .global::<Browser>()
                .set_dragged_name(name.unwrap_or_default().into());
        });
    }

    /// What is dragged and where it falls, if it can be moved there.
    fn drop_place(&self, row: i32, part: f32, level: i32) -> Option<(Uuid, DropPlace)> {
        let tab = self.tab(self.usable_tab()?)?;
        let database = tab.session.database()?;
        let object = tab.view.dragged.filter(|_| !tab.session.is_read_only())?;
        let pointer = Pointer {
            row: place(row)?,
            part,
            level: place(level).unwrap_or(0),
        };
        let place = drop_place(
            &tab.view.tree,
            database,
            tab.view.tree_order,
            tab.view.tree_form == TreeForm::Whole,
            object,
            pointer,
        )?;
        Some((object, place))
    }

    fn mark_drop(&mut self, row: i32, part: f32, level: i32) -> DropMark {
        let place = self.drop_place(row, part, level).map(|(_, place)| place);
        self.with_view(|view, _, _, _| view.announced = place);
        let line = place.and_then(|place| place.line);
        DropMark {
            group: index(place.map(|place| place.row)),
            gap: index(line.map(|line| line.gap)),
            level: line.map_or(0, |line| int(line.level)),
        }
    }

    fn drop_at(&mut self, row: i32, part: f32, level: i32) {
        let target = self.drop_place(row, part, level);
        let Some(id) = self.usable_tab() else { return };
        let Some(tab) = self.tab_mut(id) else { return };
        let announced = tab.view.announced.take();
        tab.view.dragged = None;
        // The tree can have changed below the mouse, for example by a sync.
        // Nothing goes where the user has not seen it.
        let target = target.filter(|(_, place)| Some(*place) == announced);
        let Some((object, place)) = target else {
            return;
        };
        if self.move_to(id, object, place.group, place.position) {
            let database = self.tab(id).and_then(|tab| tab.session.database());
            if database.is_some_and(|database| database.group(object).is_some()) {
                self.reveal_group(id, object);
            } else {
                self.reveal_entry(id, object);
            }
        }
    }

    /// Moves a group or an entry, to this number among those of its kind there
    /// or to the end. Returns whether it was somewhere else before.
    pub(super) fn move_to(
        &mut self,
        id: TabId,
        object: Uuid,
        group: Uuid,
        position: Option<usize>,
    ) -> bool {
        let result = self.change(id, |database, now| {
            edit::move_to(database, object, group, position, now)
        });
        let is_moved = result == Ok(true);
        self.report(id, result);
        is_moved
    }

    /// The tree.
    pub(super) fn show_tree(&mut self, window: &MainWindow) {
        let Some(id) = self.current_tab() else { return };
        let Some(tab) = self.tab(id) else { return };
        if tab.session.database().is_none() {
            return;
        }
        let (view, browser) = (&tab.view, window.global::<Browser>());
        let revision = view.tree_revision;
        let marked = tab.marked_row();
        // The mark counts the rows, so the rows come first.
        if self.shown.tree != revision {
            let rows = view.tree.iter();
            let rows = rows.map(|row| tree_row(row, &tab.pictures));
            self.lists.tree.set(rows.collect());
        }
        browser.set_goes_in(view.tree_form == TreeForm::Inside);
        browser.set_current_row(index(marked));
        browser.set_strong_line(strong_line(tree_lines::highlight(&view.tree, marked)));
        self.place_folder(window, id);
        if self.shown.tree == 0 {
            self.show_search_text();
        }
        self.shown.tree = revision;
    }

    /// What is around the content of a database, whatever is shown of it: the
    /// filters and the menus.
    pub(super) fn show_tools(&self, window: &MainWindow) {
        let tab = self.current_tab().and_then(|id| self.tab(id));
        let Some(tab) = tab.filter(|tab| tab.session.database().is_some()) else {
            return;
        };
        let (view, browser) = (&tab.view, window.global::<Browser>());
        browser.set_content(match view.content {
            Content::Group => ListContent::Group,
            Content::Expired => ListContent::Expired,
            Content::Attached => ListContent::Attached,
            Content::Search(_) => ListContent::Search,
        });
        browser.set_expired_count(int(view.expired.len()));
        browser.set_attached_count(int(view.attached_count));
        browser.set_read_only(tab.session.is_read_only());
        self.show_menus(tab);
    }

    /// The field for the search shows what the list shows.
    pub(super) fn show_search_text(&self) {
        let tab = self.current_tab().and_then(|id| self.tab(id));
        let text = tab.map_or("", |tab| tab.view.content.search_text());
        self.window()
            .global::<Browser>()
            .set_search_text(text.into());
    }

    pub(super) fn clear_tree(&mut self, window: &MainWindow) {
        let browser = window.global::<Browser>();
        self.lists.tree.set(Vec::new());
        browser.set_search_text("".into());
        browser.set_dragged_name("".into());
        browser.set_expired_count(0);
        browser.set_attached_count(0);
        self.shown.tree = 0;
    }
}

/// The line that stands out as the window draws it.
fn strong_line(highlight: Option<Highlight>) -> StrongLine {
    match highlight {
        Some(Highlight { level, rows }) => StrongLine {
            level: int(level),
            first: int(*rows.start()),
            last: int(*rows.end()),
        },
        None => StrongLine {
            level: index(None),
            ..StrongLine::default()
        },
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
