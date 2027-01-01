//! What is shown of a database: the tree, the list and what is selected in
//! them (UI-10, UI-15, UI-16).

use std::collections::BTreeSet;

use keemesh_core::model::{Database, Time, Uuid};
use keemesh_platform::Moment;

use super::{switching::Wish, tab::Tab};
use crate::presenter::{
    details::{self, Details},
    draft::Target,
    drop_place::{DropPlace, ListPlace},
    entries::{self, EntryRow, Order},
    tree::{self, Members, TreeOrder, TreeRow},
};

/// What the list shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) enum Content {
    /// The entries of the selected group.
    #[default]
    Group,
    Expired,
    /// The entries with attachments.
    Attached,
    /// The entries that match this text.
    Search(String),
}

impl Content {
    /// What a text in the field for the search asks for. Without a text the
    /// group comes back.
    pub(super) fn for_search(text: &str) -> Self {
        if text.trim().is_empty() {
            Self::Group
        } else {
            Self::Search(text.to_owned())
        }
    }

    /// The text of the search.
    pub(super) fn search_text(&self) -> &str {
        match self {
            Self::Search(text) => text,
            Self::Group | Self::Expired | Self::Attached => "",
        }
    }
}

/// What the tree shows (UI-15, UI-21).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum TreeForm {
    /// Groups that unfold in place, with their entries.
    #[default]
    Whole,
    /// The groups alone, beside the list that has the entries. There the group
    /// of an entry stands for it.
    Groups,
    /// The content of one group, and a way into the groups in it. Only in the
    /// compact layout.
    Inside,
}

/// The tree, the list and the details of a database.
pub(super) struct View {
    /// Change with everything that the tree or the list shows, so that the
    /// window gets the rows only then.
    pub(super) tree_revision: u64,
    pub(super) list_revision: u64,
    pub(super) expanded: BTreeSet<Uuid>,
    pub(super) tree: Vec<TreeRow>,
    pub(super) tree_order: TreeOrder,
    pub(super) tree_form: TreeForm,
    /// The group that is shown in [`TreeForm::Inside`].
    pub(super) folder: Uuid,
    /// The groups through which the user has come to it, with the place where
    /// each list stood.
    pub(super) folders_before: Vec<(Uuid, f32)>,
    /// The tree shows something else and has to stand at `tree_y`.
    pub(super) has_tree_moved: bool,
    pub(super) group: Uuid,
    pub(super) content: Content,
    pub(super) entries: Vec<EntryRow>,
    pub(super) entry: Option<Uuid>,
    /// The page of the selected entry covers the list. Only in the compact
    /// layout (UI-22).
    pub(super) is_entry_open: bool,
    /// The bar is the field for the search, perhaps without a text yet. Only
    /// in the compact layout.
    pub(super) is_search_open: bool,
    /// The settings of the database cover everything else of it.
    pub(super) is_settings_open: bool,
    /// Where the tree and the matches of the compact layout stand while they
    /// are not shown.
    pub(super) tree_y: f32,
    pub(super) matches_y: f32,
    /// The matches are other ones, so the list begins at the top.
    pub(super) are_matches_new: bool,
    pub(super) order: Order,
    pub(super) details: Option<Details>,
    pub(super) revealed: details::Revealed,
    /// The entries that have expired.
    pub(super) expired: BTreeSet<Uuid>,
    /// How many entries have attachments.
    pub(super) attached_count: usize,
    /// The group or the entry that is dragged with the mouse.
    pub(super) dragged: Option<Uuid>,
    /// Where the tree shows that it falls.
    pub(super) announced: Option<DropPlace>,
    /// Where the list shows that it falls.
    pub(super) announced_in_list: Option<ListPlace>,
    /// What the user has chosen while the editor has changes. It waits for the
    /// answer to the question about them.
    pub(super) wish: Option<Wish>,
    /// When the file was looked at for the last time (DB-09).
    pub(super) looked_at: Option<Moment>,
    /// The minute for which it is known what has expired.
    pub(super) minute: i64,
}

impl Default for View {
    /// For a locked database: nothing.
    fn default() -> Self {
        Self {
            tree_revision: 0,
            list_revision: 0,
            expanded: BTreeSet::new(),
            tree: Vec::new(),
            tree_order: TreeOrder::default(),
            tree_form: TreeForm::default(),
            folder: Uuid::ZERO,
            folders_before: Vec::new(),
            has_tree_moved: false,
            group: Uuid::ZERO,
            content: Content::default(),
            entries: Vec::new(),
            entry: None,
            is_entry_open: false,
            is_search_open: false,
            is_settings_open: false,
            tree_y: 0.0,
            matches_y: 0.0,
            are_matches_new: false,
            order: Order::default(),
            details: None,
            revealed: details::Revealed::new(),
            expired: BTreeSet::new(),
            attached_count: 0,
            dragged: None,
            announced: None,
            announced_in_list: None,
            wish: None,
            looked_at: None,
            minute: 0,
        }
    }
}

impl View {
    /// Reads everything anew from the database. What was selected stays
    /// selected if it is still there.
    pub(super) fn refresh(&mut self, database: &Database, icon_names: &[&str], now: Time) {
        if database.group(self.group).is_none() {
            self.group = database.root.uuid;
        }
        if database.group(self.folder).is_none() {
            self.go_to_folder(database.root.uuid);
        }
        // An error is a lack of memory. The next change tries it again.
        self.expired = entries::expired(database, now).unwrap_or_default();
        self.attached_count = entries::attached_count(database).unwrap_or_default();
        self.minute = now.seconds().div_euclid(60);
        self.read_tree(database, now);
        self.read_list(database, icon_names, now);
    }

    /// Lets the window get all rows again: pictures in them have changed.
    pub(super) fn draw_again(&mut self) {
        self.tree_revision += 1;
        self.list_revision += 1;
    }

    /// Lets the tree show another group in [`TreeForm::Inside`], from its
    /// beginning. Its rows are read after that.
    pub(super) fn go_to_folder(&mut self, group: Uuid) {
        if self.folder != group {
            self.folder = group;
            self.folders_before.clear();
            self.tree_y = 0.0;
            self.has_tree_moved = true;
        }
    }

    /// Reads the rows of the tree anew.
    pub(super) fn read_tree(&mut self, database: &Database, now: Time) {
        let (open, order, expired) = (&self.expanded, self.tree_order, &self.expired);
        self.tree = match self.tree_form {
            TreeForm::Whole => tree::visible(database, open, Members::All { expired }, order, now),
            TreeForm::Groups => tree::visible(database, open, Members::Groups, order, now),
            TreeForm::Inside => tree::inside(database, self.folder, expired, order, now),
        };
        self.tree_revision += 1;
    }

    /// Reads the list and the details anew.
    pub(super) fn read_list(&mut self, database: &Database, icon_names: &[&str], now: Time) {
        // An open page keeps its entry as long as there is one, also if it is
        // moved or if the filter no longer finds it. The group goes with it.
        let on_page = self.entry.filter(|_| self.is_entry_open);
        let on_page = on_page.filter(|entry| database.entry(*entry).is_some());
        if self.content == Content::Group
            && let Some(group) = on_page.and_then(|entry| tree::around(database, entry).pop())
        {
            self.group = group;
        }
        let (expired, order) = (&self.expired, self.order);
        let rows = match &self.content {
            Content::Group => {
                let group = database.group(self.group).unwrap_or(&database.root);
                entries::of_group(database, group, expired, order)
            }
            Content::Expired => entries::of_expired(database, now, order),
            Content::Attached => entries::of_attached(database, expired, order),
            Content::Search(text) => entries::of_search(database, text, icon_names, expired, order)
                .map(Option::unwrap_or_default),
        };
        let before = self.entry_place();
        // An error is a lack of memory or a search that cannot be used. The
        // list is empty then, and the next change reads it again.
        self.entries = rows.unwrap_or_default();
        if self.entry_place().is_none() && on_page.is_none() {
            // The neighbour of an entry that has gone, so that the keyboard
            // can go on from there.
            let last = self.entries.len().checked_sub(1);
            let near = before.zip(last).map(|(before, last)| before.min(last));
            let near = near.and_then(|near| self.entries.get(near));
            self.entry = near.map(|row| row.uuid);
            self.is_entry_open = false;
            self.revealed.clear();
        }
        self.read_details(database, now);
        self.list_revision += 1;
    }

    /// Reads the details of the selected entry anew.
    fn read_details(&mut self, database: &Database, now: Time) {
        let entry = self.entry.and_then(|entry| database.entry(entry));
        self.details = entry.and_then(|entry| Details::of(database, entry, now).ok());
    }

    /// Selects an entry of the list.
    pub(super) fn select_entry(&mut self, entry: Option<Uuid>, database: &Database, now: Time) {
        if self.entry != entry {
            self.entry = entry;
            self.is_entry_open = false;
            // What was shown is hidden again (SEC-30).
            self.revealed.clear();
            self.read_details(database, now);
        }
    }

    /// Lets the list show something else, with nothing selected.
    pub(super) fn turn_to(
        &mut self,
        content: Content,
        database: &Database,
        icon_names: &[&str],
        now: Time,
    ) {
        self.content = content;
        self.entry = None;
        self.is_entry_open = false;
        self.matches_y = 0.0;
        self.are_matches_new = true;
        self.revealed.clear();
        self.read_list(database, icon_names, now);
    }

    /// Lets the list show a group. A search or a filter ends with it.
    pub(super) fn show_group(
        &mut self,
        group: Uuid,
        database: &Database,
        icon_names: &[&str],
        now: Time,
    ) {
        if self.content != Content::Group {
            self.is_search_open = false;
        }
        self.group = group;
        self.turn_to(Content::Group, database, icon_names, now);
    }

    pub(super) fn entry_place(&self) -> Option<usize> {
        let entry = self.entry?;
        self.entries.iter().position(|row| row.uuid == entry)
    }
}

impl Tab {
    /// The group or the entry that is marked in the tree: what is open in
    /// place of the list, otherwise what is selected there.
    fn marked(&self) -> Option<Uuid> {
        if let Some(editor) = &self.editor {
            return Some(match editor.draft.target {
                Target::New { group } => group,
                Target::Existing { entry } => entry,
            });
        }
        if let Some(history) = &self.history {
            return Some(history.entry());
        }
        match self.view.content {
            Content::Group => self.view.entry.or(Some(self.view.group)),
            // The mark says where the entry was found.
            Content::Expired | Content::Attached | Content::Search(_) => self.view.entry,
        }
    }

    /// The row of the tree that is marked.
    pub(super) fn marked_row(&self) -> Option<usize> {
        let database = self.session.database()?;
        tree::place_of(&self.view.tree, database, self.marked()?)
    }

    /// The group for something new: the one that is marked in the tree, or in
    /// which the marked entry lies.
    pub(super) fn group_for_new(&self) -> Uuid {
        let group = self.session.database().zip(self.marked());
        let group = group.and_then(|(database, marked)| {
            let group = tree::path_to(database, marked).last()?.uuid;
            Some(group)
        });
        group.unwrap_or(self.view.group)
    }
}
