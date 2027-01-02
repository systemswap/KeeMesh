//! The history of an entry: versions, comparison, taking back (UI-54).
//!
//! It is a page of its own and a section of the editor. Both show the same
//! view.

use keemesh_core::{
    edit,
    model::{Database, Time, Uuid},
};
use slint::{ComponentHandle, Model, SharedString};

use super::{
    Desk, Handle, connect,
    convert::{self, line, with_rest},
    editor::Editor,
    tab::TabId,
};
use crate::{
    generated::{self, History, MainWindow, PartNames, PartValue, PartValues, StandardIcons},
    presenter::{
        date,
        history::{self, ComparedPart, Content, Revealed, VersionRow},
        shortened::{LINE, REST, ROWS, Room, beginning},
        size,
    },
};

/// The history of an entry as it is shown.
pub(super) struct HistoryView {
    entry: Uuid,
    title: String,
    versions: Vec<VersionRow>,
    /// The place in the list. 0 is the current version.
    selected: Option<usize>,
    parts: Vec<ComparedPart>,
    revealed: Revealed,
    is_shortened: bool,
    problem: &'static str,
}

impl HistoryView {
    /// The history of an entry with the newest earlier version selected.
    pub(super) fn of(database: &Database, entry: Uuid) -> Option<Self> {
        let mut view = Self {
            entry,
            title: String::new(),
            versions: Vec::new(),
            selected: Some(1),
            parts: Vec::new(),
            revealed: Revealed::new(),
            is_shortened: false,
            problem: "",
        };
        view.refresh(database).then_some(view)
    }

    /// The entry whose history this is.
    pub(super) fn entry(&self) -> Uuid {
        self.entry
    }

    /// Reads the entry anew. Returns whether it is still there.
    fn refresh(&mut self, database: &Database) -> bool {
        let Some(entry) = database.entry(self.entry) else {
            return false;
        };
        self.title = beginning(entry.current.title(), LINE).into_owned();
        match history::versions(entry) {
            Ok(versions) => self.versions = versions,
            Err(error) => {
                self.versions = Vec::new();
                self.problem = error.code();
            }
        }
        self.is_shortened = history::is_at_limit(database, entry);
        self.selected = self
            .selected
            .filter(|selected| *selected < self.versions.len());
        self.compare(database);
        true
    }

    fn compare(&mut self, database: &Database) {
        self.parts = Vec::new();
        let entry = database.entry(self.entry);
        let Some((entry, index)) = entry.zip(self.selected_version()) else {
            return;
        };
        let Some(earlier) = entry.earlier_versions().get(index) else {
            return;
        };
        match history::compare(database, earlier, &entry.current) {
            Ok(parts) => self.parts = parts,
            Err(error) => self.problem = error.code(),
        }
    }

    /// The number of the selected version for the core. `None` for the current
    /// version.
    fn selected_version(&self) -> Option<usize> {
        self.versions.get(self.selected?)?.index
    }

    fn select(&mut self, place: Option<usize>, database: &Database) {
        let place = place.filter(|place| *place < self.versions.len());
        if self.selected != place {
            self.selected = place;
            // What was shown is hidden again (SEC-30).
            self.revealed.clear();
            self.problem = "";
            self.compare(database);
        }
    }
}

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<History>();
        on_select => |desk, index| desk.with_history(|view, database| {
            view.select(convert::place(index), database);
        });
        on_restore => |desk| desk.restore_version();
        on_take_over => |desk, index| desk.take_over_part(index);
        on_reveal => |desk, index| desk.with_history(|view, _| {
            if let Some(index) = convert::place(index)
                && !view.revealed.remove(&index)
            {
                view.revealed.insert(index);
            }
        });
        on_close => |desk| if let Some(id) = desk.usable_tab() {
            desk.close_history(id);
        };
    }
}

impl super::Tab {
    /// The history that is shown: that of the editor or the page of its own.
    fn shown_history(&self) -> Option<&HistoryView> {
        match &self.editor {
            Some(editor) => editor.history.as_ref(),
            None => self.history.as_ref(),
        }
    }

    /// Taking something back would mix with what has been entered.
    fn is_history_blocked(&self) -> bool {
        self.editor.as_ref().is_some_and(Editor::is_changed)
    }
}

impl Desk {
    /// Opens the history of an entry as a page of its own.
    pub(super) fn open_history(&mut self, id: TabId, entry: Uuid) {
        if let Some(tab) = self.tab_mut(id)
            && let Some(database) = tab.session.database()
        {
            tab.history = HistoryView::of(database, entry);
            self.show_in_tree(id, entry);
        }
    }

    pub(super) fn close_history(&mut self, id: TabId) {
        if let Some(tab) = self.tab_mut(id) {
            tab.history = None;
        }
    }

    /// The history that is shown, together with its database.
    fn with_history(&mut self, act: impl FnOnce(&mut HistoryView, &Database)) {
        let id = self.usable_tab();
        let Some(tab) = id.and_then(|id| self.tab_mut(id)) else {
            return;
        };
        let Some(database) = tab.session.database() else {
            return;
        };
        let view = match &mut tab.editor {
            Some(editor) => editor.history.as_mut(),
            None => tab.history.as_mut(),
        };
        if let Some(view) = view {
            act(view, database);
        }
    }

    /// Reads the histories of a database anew after a change.
    pub(super) fn refresh_history(&mut self, id: TabId) {
        let Some(tab) = self.tab_mut(id) else { return };
        let Some(database) = tab.session.database() else {
            return;
        };
        let is_gone = |view: &mut HistoryView| !view.refresh(database);
        tab.history.take_if(is_gone);
        if let Some(editor) = &mut tab.editor {
            editor.history.take_if(|view| !view.refresh(database));
        }
    }

    /// Makes the selected version the current one. That is a change like any
    /// other and can be undone here in the same way, so nobody is asked.
    fn restore_version(&mut self) {
        self.take_back(edit::restore_version);
    }

    /// Takes over one part of the selected version.
    fn take_over_part(&mut self, index: i32) {
        let tab = self.usable_tab().and_then(|id| self.tab(id));
        let view = tab.and_then(super::Tab::shown_history);
        let part = view
            .zip(convert::place(index))
            .and_then(|(view, index)| view.parts.get(index));
        let part = part.filter(|part| part.is_single && part.differs);
        if let Some(part) = part.map(|part| part.part.clone()) {
            self.take_back(|database, entry, index, now| {
                edit::restore_part(database, entry, index, &part, now)
            });
        }
    }

    fn take_back(
        &mut self,
        change: impl FnOnce(&mut Database, Uuid, usize, Time) -> keemesh_core::Result<bool>,
    ) {
        let Some(id) = self.usable_tab() else { return };
        let Some(tab) = self.tab(id) else { return };
        if tab.is_history_blocked() || tab.session.is_read_only() {
            return;
        }
        let Some(view) = tab.shown_history() else {
            return;
        };
        let Some(index) = view.selected_version() else {
            return;
        };
        let entry = view.entry;
        let result = self.change(id, |database, now| change(database, entry, index, now));
        let is_changed = result == Ok(true);
        self.with_history(|view, database| match result {
            // The version that was current is a row of its own now, so the
            // selected one is one row further down. The limits of the history
            // remove rows at the end only.
            Ok(true) => {
                view.problem = "";
                let selected = view.selected.map(|selected| selected + 1);
                view.select(selected, database);
            }
            Ok(false) => view.problem = "",
            Err(code) => view.problem = code,
        });
        if is_changed {
            self.reopen_editor(id);
        }
    }

    pub(super) fn show_history(&self, window: &MainWindow) {
        let tab = self.current_tab().and_then(|id| self.tab(id));
        let Some((tab, view)) = tab.and_then(|tab| Some((tab, tab.shown_history()?))) else {
            self.clear_history(window);
            return;
        };
        let page = window.global::<History>();
        let mut room = Room::new();
        let versions = view.versions.iter();
        let versions = versions.map(|row| self.version_row(window, row, &mut room));
        self.lists.versions.set(versions.collect());
        let mut room = Room::new();
        let parts = view.parts.iter().enumerate().take(ROWS);
        let parts = parts.map(|(index, part)| {
            let is_revealed = view.revealed.contains(&index);
            self.part_row(window, part, is_revealed, &mut room)
        });
        let parts = with_rest(parts.collect(), view.parts.len(), || {
            generated::ComparedPart {
                name: REST.into(),
                ..generated::ComparedPart::default()
            }
        });
        self.lists.compared.set(parts);
        page.set_title(view.title.as_str().into());
        page.set_selected(convert::index(view.selected));
        page.set_shortened(view.is_shortened);
        page.set_read_only(tab.session.is_read_only());
        page.set_blocked(tab.is_history_blocked());
        page.set_problem(view.problem.into());
    }

    fn version_row(
        &self,
        window: &MainWindow,
        row: &VersionRow,
        room: &mut Room,
    ) -> generated::VersionRow {
        let names = window.global::<PartNames>();
        let (form, local) = (self.date_form(), self.local_time.as_ref());
        let changes = row.changes.iter().take(ROWS).map(|part| {
            let (kind, name) = convert::part_kind(part);
            names.invoke_text(kind, line(name)).to_string()
        });
        let changes = changes.collect::<Vec<_>>().join(", ");
        let time = row.time.map(|time| date::moment_text(time, form, local));
        generated::VersionRow {
            time: time.unwrap_or_default().into(),
            changes: room.take(&changes).as_ref().into(),
            current: row.index.is_none(),
            oldest: row.is_oldest,
            merged: row.is_merged,
        }
    }

    fn part_row(
        &self,
        window: &MainWindow,
        part: &ComparedPart,
        is_revealed: bool,
        room: &mut Room,
    ) -> generated::ComparedPart {
        let (kind, name) = convert::part_kind(&part.part);
        let is_hidden = part.is_protected && !is_revealed;
        let mut value = |content: &Content| {
            // A hidden value does not leave the program.
            if is_hidden {
                SharedString::default()
            } else {
                self.value_text(window, content, room)
            }
        };
        let length = |content: &Content| match content {
            Content::Text(text) => convert::int(text.expose().chars().count()),
            _ => 0,
        };
        generated::ComparedPart {
            kind,
            name: line(name),
            earlier: value(&part.earlier),
            current: value(&part.current),
            protected: part.is_protected,
            revealed: is_revealed,
            earlier_length: length(&part.earlier),
            current_length: length(&part.current),
            differs: part.differs,
            single: part.is_single,
        }
    }

    /// What a version has in one of its parts, as text.
    fn value_text(&self, window: &MainWindow, content: &Content, room: &mut Room) -> SharedString {
        let texts = window.global::<PartValues>();
        let (form, local) = (self.date_form(), self.local_time.as_ref());
        match content {
            Content::Missing => SharedString::default(),
            Content::Text(text) => room.take(text.expose()).as_ref().into(),
            Content::File(bytes) => {
                size::text(*bytes, if self.is_german() { ',' } else { '.' }).into()
            }
            Content::Tags(tags) => room.take(&tags.join(", ")).as_ref().into(),
            Content::Icon(number) => {
                let names = window.global::<StandardIcons>().get_names();
                let place = usize::try_from(*number).ok();
                let name = place.and_then(|place| names.row_data(place));
                name.unwrap_or_else(|| number.to_string().into())
            }
            Content::OwnIcon => texts.invoke_text(PartValue::OwnIcon),
            Content::Expiry(None) => texts.invoke_text(PartValue::Never),
            Content::Expiry(Some(time)) => date::expiry_text(*time, form, local).into(),
            Content::Switch(true) => texts.invoke_text(PartValue::On),
            Content::Switch(false) => texts.invoke_text(PartValue::Off),
            Content::Something => texts.invoke_text(PartValue::Something),
        }
    }

    pub(super) fn clear_history(&self, window: &MainWindow) {
        self.lists.versions.set(Vec::new());
        self.lists.compared.set(Vec::new());
        window.global::<History>().set_title("".into());
    }
}
