//! The icons of a database in the settings (ICON-20 to ICON-25).

use std::collections::{HashMap, HashSet};

use keemesh_core::{
    edit::{self, IconUses},
    model::{Database, Uuid},
};
use slint::ComponentHandle;

use super::{
    Desk, Handle, Place, connect,
    convert::{index, int, line, place},
    icon_files::Goal,
    icon_picker::import_notes,
    tab::{Tab, TabId},
};
use crate::{
    generated::{self, Choice, IconRow, MainWindow, Pick, PreferencesSection},
    presenter::{
        icon::{self, IconRef, NameSearch, OwnIcon},
        import::Report,
        size,
    },
};

/// What the user sees and has selected in the list.
#[derive(Default)]
pub(super) struct IconList {
    /// The database that the user has chosen, if it was not the one from which
    /// the settings were opened.
    chosen: Option<TabId>,
    /// The database to which everything below belongs.
    tab: Option<TabId>,
    search: String,
    selected: HashSet<Uuid>,
    /// Where the keyboard is.
    current: Option<Uuid>,
    /// Where a selection of several rows starts.
    anchor: Option<Uuid>,
    /// The icons that fit the search. `None`: they have to be read anew.
    rows: Option<Vec<Row>>,
    /// The number of all icons, and of those that nothing uses.
    count: usize,
    unused: usize,
    /// What has become of pictures that were to be added, for each database.
    imports: HashMap<TabId, Import>,
}

struct Row {
    icon: OwnIcon,
    uses: IconUses,
}

#[derive(Default)]
struct Import {
    is_running: bool,
    report: Report,
}

impl IconList {
    /// For settings that are opened: nothing is selected, and what was said
    /// about earlier pictures is known.
    pub(super) fn start_afresh(&mut self) {
        let mut imports = std::mem::take(&mut self.imports);
        imports.retain(|_, import| import.is_running);
        *self = Self {
            imports,
            ..Self::default()
        };
    }

    fn turn_to(&mut self, tab: Option<TabId>) {
        if self.tab != tab {
            *self = Self {
                chosen: self.chosen,
                tab,
                imports: std::mem::take(&mut self.imports),
                ..Self::default()
            };
        }
    }

    /// Forgets everything about a database that is locked now.
    pub(super) fn forget(&mut self, tab: TabId) {
        self.imports.remove(&tab);
        if self.tab == Some(tab) {
            self.turn_to(None);
        }
    }

    /// The database has changed.
    pub(super) fn mark_outdated(&mut self, tab: TabId) {
        if self.tab == Some(tab) {
            self.rows = None;
        }
    }

    pub(super) fn note_import(&mut self, tab: TabId, is_running: bool, report: Report) {
        self.imports.insert(tab, Import { is_running, report });
    }

    pub(super) fn is_importing(&self, tab: TabId) -> bool {
        let import = self.imports.get(&tab);
        import.is_some_and(|import| import.is_running)
    }

    /// Reads the rows if something has changed. What is no longer shown is no
    /// longer selected: nobody should remove an icon that they do not see.
    fn read(&mut self, database: &Database, unused: impl FnOnce() -> usize) {
        if self.rows.is_some() {
            return;
        }
        let icons = icon::own_icons(database);
        self.count = icons.len();
        self.unused = unused();
        // An error is a lack of memory. The next change tries it again.
        let uses = edit::icon_uses(database).unwrap_or_default();
        let search = NameSearch::new(&self.search);
        let icons = icons.into_iter();
        let icons = icons.filter(|icon| search.finds(icon.name.expose()));
        let rows = icons.map(|icon| Row {
            uses: uses.get(&icon.uuid).copied().unwrap_or_default(),
            icon,
        });
        let rows: Vec<Row> = rows.collect();
        let is_there = |icon: &Uuid| rows.iter().any(|row| row.icon.uuid == *icon);
        self.selected.retain(is_there);
        self.current = self.current.filter(is_there);
        self.anchor = self.anchor.filter(is_there);
        self.rows = Some(rows);
    }

    fn place_of(&self, icon: Option<Uuid>) -> Option<usize> {
        let rows = self.rows.as_ref()?;
        rows.iter().position(|row| Some(row.icon.uuid) == icon)
    }

    /// Selects a row, as the mouse and the keyboard do.
    fn pick(&mut self, index: i32, how: Pick) {
        let anchor = self.place_of(self.anchor);
        let rows = self.rows.as_deref().unwrap_or_default();
        let Some((index, row)) = place(index).and_then(|index| Some((index, rows.get(index)?)))
        else {
            return;
        };
        let icon = row.icon.uuid;
        match how {
            Pick::One => self.selected = HashSet::from([icon]),
            Pick::Toggle => {
                if !self.selected.remove(&icon) {
                    self.selected.insert(icon);
                }
            }
            Pick::Range => {
                let anchor = anchor.unwrap_or(index);
                let range = &rows[anchor.min(index)..=anchor.max(index)];
                self.selected = range.iter().map(|row| row.icon.uuid).collect();
            }
        }
        if how != Pick::Range || anchor.is_none() {
            self.anchor = Some(icon);
        }
        self.current = Some(icon);
    }

    fn pick_all(&mut self) {
        let rows = self.rows.iter().flatten();
        self.selected = rows.map(|row| row.icon.uuid).collect();
    }

    /// The selected icons in the order of the list.
    pub(super) fn selected(&self) -> Vec<Uuid> {
        let rows = self.rows.iter().flatten().map(|row| row.icon.uuid);
        rows.filter(|icon| self.selected.contains(icon)).collect()
    }
}

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<generated::IconList>();
        on_choose_database => |desk, index| {
            let tab = place(index).and_then(|index| desk.tabs.get(index));
            desk.icon_list.chosen = tab.map(|tab| tab.id);
        };
        on_find => |desk, text| {
            desk.icon_list.search = text.into();
            desk.icon_list.rows = None;
        };
        on_pick => |desk, index, how| desk.icon_list.pick(index, how);
        on_pick_all => |desk| desk.icon_list.pick_all();
        on_add => |desk| if let Some(id) = desk.changeable_icons() {
            desk.choose_pictures(Goal::Database(id));
        };
        on_rename => |desk| desk.rename_selected_icon();
        on_replace => |desk| desk.replace_selected_icon();
        on_remove => |desk| desk.remove_selected_icons();
        on_remove_unused => |desk| if let Some(id) = desk.changeable_icons() {
            desk.ask_to_remove_unused_icons(id);
        };
        on_save => |desk| if let Some(id) = desk.database_of_icons() {
            desk.save(id);
        };
    }
}

impl Desk {
    /// The database whose icons the settings show, also if it is locked.
    /// `None` if they show something else.
    pub(super) fn database_of_icons(&self) -> Option<TabId> {
        let is_shown = self.place == Place::Preferences
            && self.preferences_section == Some(PreferencesSection::Icons);
        if !is_shown {
            return None;
        }
        let before = match self.place_before {
            Place::Tab(id) => Some(id),
            _ => None,
        };
        let wanted = self.icon_list.chosen.or(before);
        let wanted = wanted.and_then(|id| self.tab(id));
        let open = || self.tabs.iter().find(|tab| tab.has_content());
        let shown = wanted.or_else(open).or(self.tabs.first());
        shown.map(|tab| tab.id)
    }

    /// The same one, if its icons can be changed.
    pub(super) fn changeable_icons(&self) -> Option<TabId> {
        if self.is_quitting {
            return None;
        }
        let is_usable = |tab: &&Tab| tab.has_content() && !tab.session.is_read_only();
        let tab = self.database_of_icons().and_then(|id| self.tab(id));
        tab.filter(is_usable).map(|tab| tab.id)
    }

    /// The icon that is selected, if it is only one.
    fn selected_icon(&self) -> Option<(TabId, Uuid)> {
        let id = self.changeable_icons()?;
        match self.icon_list.selected()[..] {
            [icon] => Some((id, icon)),
            _ => None,
        }
    }

    pub(super) fn rename_selected_icon(&mut self) {
        if let Some((id, icon)) = self.selected_icon() {
            self.open_icon_name(id, None, icon);
        }
    }

    pub(super) fn replace_selected_icon(&mut self) {
        if let Some((tab, icon)) = self.selected_icon() {
            self.choose_pictures(Goal::Replace {
                tab,
                form: None,
                icon,
            });
        }
    }

    pub(super) fn remove_selected_icons(&mut self) {
        if let Some(id) = self.changeable_icons() {
            self.ask_to_remove_icons(id, self.icon_list.selected());
        }
    }

    /// Selects icons that have just been added, and those that were there
    /// already with the same picture.
    pub(super) fn select_icons(&mut self, id: TabId, icons: impl Iterator<Item = Uuid>) {
        let icons: HashSet<Uuid> = icons.collect();
        if self.icon_list.tab != Some(id) || icons.is_empty() {
            return;
        }
        // The search could hide them.
        self.icon_list.search.clear();
        self.icon_list.rows = None;
        self.icon_list.selected = icons;
        self.read_icons_anew(id);
        let first = self.icon_list.selected().first().copied();
        self.icon_list.current = first;
        self.icon_list.anchor = first;
    }

    fn read_icons_anew(&mut self, id: TabId) {
        let mut list = std::mem::take(&mut self.icon_list);
        if let Some(database) = self.tab(id).and_then(|tab| tab.session.database()) {
            list.read(database, || self.unused_icons(id).len());
        }
        self.icon_list = list;
    }

    /// Shows the list, or nothing if it is not to be seen.
    pub(super) fn show_icon_list(&mut self, window: &MainWindow) {
        let id = self.database_of_icons();
        let open = id.filter(|id| self.tab(*id).is_some_and(Tab::has_content));
        self.icon_list.turn_to(open);
        if let Some(id) = open {
            self.read_icons_anew(id);
        }
        let page = window.global::<generated::IconList>();
        let list = &self.icon_list;
        let tab = id.and_then(|id| self.tab(id));
        let databases = self.tabs.iter().filter(|_| id.is_some());
        let databases = databases.map(|tab| Choice {
            text: tab.name.as_str().into(),
            ..Choice::default()
        });
        self.lists.icon_databases.set(databases.collect());
        let place = self.tabs.iter().position(|tab| Some(tab.id) == id);
        page.set_database(index(place));
        page.set_locked(open.is_none());

        let is_german = self.is_german();
        let row = |tab: &Tab, row: &Row| IconRow {
            icon: tab.pictures.icon(IconRef {
                number: 0,
                custom: Some(row.icon.uuid),
            }),
            name: line(row.icon.name.expose()),
            size: size::text(row.icon.size, if is_german { ',' } else { '.' }).into(),
            entries: int(row.uses.entries),
            groups: int(row.uses.groups),
            earlier_versions: int(row.uses.earlier_versions),
            selected: list.selected.contains(&row.icon.uuid),
        };
        let rows = tab.into_iter().flat_map(|tab| {
            let rows = list.rows.iter().flatten();
            rows.map(move |entry| row(tab, entry))
        });
        self.lists.icon_rows.set(rows.collect());
        page.set_current(index(list.place_of(list.current)));
        page.set_selected(int(list.selected.len()));
        page.set_count(int(list.count));
        page.set_unused(int(list.unused));
        page.set_importing(open.is_some_and(|id| list.is_importing(id)));
        let import = open.and_then(|id| list.imports.get(&id));
        let notes = import.map(|import| import_notes(&import.report));
        self.lists.icon_notes.set(notes.unwrap_or_default());

        let is_by_hand = !self.config.settings.save_automatically;
        page.set_read_only(tab.is_some_and(|tab| tab.session.is_read_only()));
        page.set_unsaved(is_by_hand && tab.is_some_and(|tab| !tab.session.is_settled()));
        page.set_saving(tab.is_some_and(|tab| tab.saving.is_running()));
        if page.get_search() != list.search.as_str() {
            page.set_search(list.search.as_str().into());
        }
    }
}
