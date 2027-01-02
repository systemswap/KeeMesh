//! The entry editor: opening, saving and leaving (UI-12, UI-28).
//!
//! What has been entered is never lost without a question. Only when the
//! database is locked it is saved without asking (SEC-03).

use keemesh_core::{
    edit,
    model::{EntryVersion, Time, Uuid, field_name},
    secret::{SecretBytes, SecretText},
};
use slint::ComponentHandle;

use super::{
    Desk,
    forms::{FormId, Reads},
    history::HistoryView,
    icon_picker::{IconForm, Picker},
    questions::{Pending, Subject},
    tab::TabId,
};
use crate::{
    generated::{EditorSection, EntryEditor, Question},
    presenter::draft::{Draft, Place, Target, set_custom_icon},
};

/// An entry that is edited.
pub(super) struct Editor {
    /// Tells editors apart that were opened one after the other.
    pub(super) number: u64,
    pub(super) draft: Draft,
    pub(super) section: EditorSection,
    pub(super) is_password_revealed: bool,
    /// Whether the user has tried to save. Only then everything that is
    /// missing is a mistake.
    pub(super) is_tried: bool,
    /// The code of the error of the last action.
    pub(super) problem: &'static str,
    pub(super) picker: Picker,
    pub(super) reads: Reads,
    /// The section with the history. A new entry has none.
    pub(super) history: Option<HistoryView>,
}

impl Editor {
    /// `tab` is the one of the editor.
    pub(super) fn id(&self, tab: TabId) -> FormId {
        let number = self.number;
        FormId { tab, number }
    }

    /// What the list of the icons works on. `tab` is the one of the editor.
    pub(super) fn icon_form(&mut self, tab: TabId) -> IconForm<'_> {
        IconForm {
            id: self.id(tab),
            choice: &mut self.draft.icon,
            picker: &mut self.picker,
        }
    }

    /// Whether closing would lose something, be it a file that is still being
    /// read.
    pub(super) fn is_changed(&self) -> bool {
        self.draft.is_changed() || self.reads.are_running()
    }

    /// Adds a file that was read. Returns whether that was possible.
    pub(super) fn add_attachment(
        &mut self,
        name: &str,
        content: Result<SecretBytes, &'static str>,
    ) -> bool {
        let added = content.and_then(|content| {
            let added = self.draft.add_attachment(name, content);
            added.map_err(|error| error.code())
        });
        if let Err(code) = added {
            self.problem = code;
        }
        added.is_ok()
    }
}

/// The section in which something has to be corrected.
fn section_of(place: Place) -> EditorSection {
    match place {
        Place::Text | Place::Expiry => EditorSection::Entry,
        Place::Own(_) => EditorSection::Further,
        Place::Code => EditorSection::OneTimeCode,
    }
}

impl Desk {
    /// Opens the editor for a new entry in `group`.
    pub(super) fn open_new_entry(&mut self, id: TabId, group: Uuid) {
        let database = self.tab(id).and_then(|tab| tab.session.database());
        if let Some(draft) = database.map(|database| Draft::of_new(database, group)) {
            self.open_editor(id, draft, None);
        }
    }

    pub(super) fn open_entry(&mut self, id: TabId, entry: Uuid) {
        let (form, local) = (self.date_form(), self.local_time.as_ref());
        let database = self.tab(id).and_then(|tab| tab.session.database());
        let Some((database, object)) = database.and_then(|all| Some((all, all.entry(entry)?)))
        else {
            return;
        };
        let draft = Draft::of_existing(database, &object.current, form, local, Time::now());
        let history = HistoryView::of(database, entry);
        self.open_editor(id, draft, history);
    }

    fn open_editor(
        &mut self,
        id: TabId,
        draft: keemesh_core::Result<Draft>,
        history: Option<HistoryView>,
    ) {
        let draft = match draft {
            Ok(draft) => draft,
            Err(error) => return self.report_problem(Some(id), error.code()),
        };
        self.next_editor += 1;
        let number = self.next_editor;
        let object = match draft.target {
            Target::New { group } => group,
            Target::Existing { entry } => entry,
        };
        if let Some(tab) = self.tab_mut(id) {
            tab.editor = Some(Editor {
                number,
                draft,
                section: EditorSection::Entry,
                is_password_revealed: false,
                is_tried: false,
                problem: "",
                picker: Picker::default(),
                reads: Reads::default(),
                history,
            });
            // The user sees all the time where the entry is (UI-12).
            self.show_in_tree(id, object);
        }
    }

    /// Reads the entry anew after something of its history was taken back.
    /// Only for an editor without changes.
    pub(super) fn reopen_editor(&mut self, id: TabId) {
        let Some(before) = self.tab_mut(id).and_then(|tab| tab.editor.take()) else {
            return;
        };
        let Target::Existing { entry } = before.draft.target else {
            return;
        };
        self.open_entry(id, entry);
        if let Some(editor) = self.tab_mut(id).and_then(|tab| tab.editor.as_mut()) {
            // The version that was selected stays selected.
            editor.history = before.history;
            editor.section = before.section;
            editor.is_password_revealed = before.is_password_revealed;
        }
    }

    /// Saves the entry and closes the editor, as soon as all files for it were
    /// read. If something cannot be used, the editor stays open and shows what.
    pub(super) fn save_editor(&mut self, id: TabId) {
        let local = self.local_time.as_ref();
        let tab = self.tabs.iter_mut().find(|tab| tab.id == id);
        let Some(editor) = tab.and_then(|tab| tab.editor.as_mut()) else {
            return;
        };
        editor.is_tried = true;
        editor.problem = "";
        if editor.reads.hold_up() {
            return;
        }
        if let Some(obstacle) = editor.draft.obstacles(local).first() {
            editor.section = section_of(obstacle.place);
            return;
        }
        let version = editor.draft.finish(local);
        match self.store_draft(id, version) {
            Ok(()) => self.note_finished_change(id),
            Err(code) => {
                if let Some(editor) = self.tab_mut(id).and_then(|tab| tab.editor.as_mut()) {
                    editor.problem = code;
                }
            }
        }
    }

    /// Saves as much as possible of what is in the editor (SEC-03). The error
    /// is a code for the window; the editor stays open then.
    pub(super) fn save_editor_without_asking(&mut self, id: TabId) -> Result<(), &'static str> {
        let local = self.local_time.as_ref();
        let tab = self.tabs.iter_mut().find(|tab| tab.id == id);
        let Some(editor) = tab.and_then(|tab| tab.editor.as_mut()) else {
            return Ok(());
        };
        let version = editor.draft.finish_without_asking(local);
        self.store_draft(id, version)
    }

    /// Changes the database to what the editor has and closes the editor.
    fn store_draft(
        &mut self,
        id: TabId,
        version: keemesh_core::Result<EntryVersion>,
    ) -> Result<(), &'static str> {
        let mut version = version.map_err(|error| error.code())?;
        let editor = self.tab(id).and_then(|tab| tab.editor.as_ref());
        let Some(draft) = editor.map(|editor| &editor.draft) else {
            return Ok(());
        };
        let (target, new_icons) = (draft.target, draft.icon.new.clone());
        let shown_group = self.tab(id).map(|tab| tab.view.group);
        let entry = self.change_with_icons(id, &new_icons, |database, icons, now| {
            let icon = version.custom_icon();
            set_custom_icon(&mut version, icon.map(|icon| icons.in_database(icon)));
            // A sync can have taken the entry or the group away meanwhile. What was
            // entered gets a place of its own then, also when a lock saves it.
            let group = match target {
                Target::Existing { entry } if database.entry(entry).is_some() => {
                    edit::change_entry(database, entry, version, now)?;
                    return Ok(entry);
                }
                Target::Existing { .. } => {
                    version.uuid = Uuid::ZERO;
                    shown_group
                }
                Target::New { group } => Some(group),
            };
            let group = group.filter(|group| database.group(*group).is_some());
            let group = group.unwrap_or(database.root.uuid);
            edit::add_entry(database, group, version, now)
        })?;
        if let Some(tab) = self.tab_mut(id) {
            tab.editor = None;
        }
        self.reveal_entry(id, entry);
        Ok(())
    }

    /// The user wants to leave the editor.
    pub(super) fn cancel_editor(&mut self, id: TabId) {
        let Some(tab) = self.tab_mut(id) else { return };
        if tab.editor.as_ref().is_some_and(Editor::is_changed) {
            self.ask(Pending::about(Question::LeaveEditor, Subject::Tab(id)));
        } else {
            tab.editor = None;
        }
    }

    /// The answer "save" to the question about the editor.
    pub(super) fn save_editor_and_leave(&mut self, id: TabId) {
        self.save_editor(id);
        if self.tab(id).is_some_and(|tab| tab.editor.is_some()) {
            // Something has to be corrected first, or a file is still read.
            self.stay(id);
        } else {
            self.forget_finished_change(id);
            self.go_on_leaving(id);
            self.fulfil_wish(id);
        }
    }

    /// The answer "discard" to the question about the editor.
    pub(super) fn drop_editor_and_leave(&mut self, id: TabId) {
        if let Some(tab) = self.tab_mut(id) {
            tab.editor = None;
        }
        self.go_on_leaving(id);
        self.fulfil_wish(id);
    }

    /// Puts a password of the generator into the editor.
    pub(super) fn set_generated_password(&mut self, password: &SecretText) {
        self.with_editor(|editor, window| {
            window
                .global::<EntryEditor>()
                .set_password(password.expose().into());
            editor.set_text(field_name::PASSWORD, password.expose());
        });
    }
}
