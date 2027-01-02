//! A database in a tab.

use keemesh_core::{
    kdbx::Attachment,
    model::{Time, Uuid},
};
use keemesh_service::{Occasion, Session, SessionState};

use super::{
    Desk, editor::Editor, history::HistoryView, pictures::Pictures, relocate::Relocation,
    saving::Saving, sync::Syncing, unlock::UnlockForm, view::View,
};
use crate::generated::{Notice, Page};

/// Names a tab for as long as the program runs. Its place in the row can
/// change while a job works for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct TabId(pub(super) u64);

/// A database in a tab.
pub(super) struct Tab {
    pub(super) id: TabId,
    pub(super) session: Session,
    pub(super) name: String,
    /// What has been entered to unlock it.
    pub(super) unlock: UnlockForm,
    /// The tree, the list and the details.
    pub(super) view: View,
    pub(super) editor: Option<Editor>,
    /// The history as a page of its own. In the editor it is a section.
    pub(super) history: Option<HistoryView>,
    pub(super) saving: Saving,
    pub(super) sync: Syncing,
    pub(super) relocation: Relocation,
    /// Why the database is being closed or locked, until that has happened or
    /// the user has gone back.
    pub(super) leaving: Option<Occasion>,
    /// The lock that has hidden the content although it is still in memory,
    /// see `Session::hide`. It is tried until it succeeds, also after the user
    /// has tried to do something else and gone back.
    pub(super) hidden_for: Option<Occasion>,
    /// When the first change was made that the file does not have.
    pub(super) unsaved_since: Option<Time>,
    /// The user has just finished a change in an editor, and the file does not have
    /// it yet, see `Desk::invite_if_due`.
    pub(super) has_finished_change: bool,
    /// What locks the database but has to wait, because its key is just being
    /// checked: the user would have to enter it again.
    pub(super) held: Vec<Held>,
    /// What happens to the database when the program ends. `None`: that is
    /// not decided yet.
    pub(super) at_the_end: Option<AtTheEnd>,
    pub(super) notices: Vec<Notice>,
    pub(super) pictures: Pictures,
    /// The attachments for which the user is choosing a file, with the numbers
    /// of the choices. What is written is what the user has pressed on, even if
    /// the entry has changed since; and locking takes it away like everything
    /// else.
    pub(super) outgoing: Vec<(u64, Attachment)>,
}

/// The result of a job that is taken over later.
pub(super) type Held = Box<dyn FnOnce(&mut Desk)>;

/// What happens to an open database when the program ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AtTheEnd {
    /// The file has every change.
    Lock,
    /// The user wants to throw away the changes.
    Discard,
}

impl Tab {
    pub(super) fn new(id: TabId, session: Session, name: String, unlock: UnlockForm) -> Self {
        Self {
            id,
            session,
            name,
            unlock,
            view: View::default(),
            editor: None,
            history: None,
            saving: Saving::default(),
            sync: Syncing::default(),
            relocation: Relocation::default(),
            leaving: None,
            hidden_for: None,
            unsaved_since: None,
            has_finished_change: false,
            held: Vec::new(),
            at_the_end: None,
            notices: Vec::new(),
            pictures: Pictures::default(),
            outgoing: Vec::new(),
        }
    }

    /// Whether the user can see and change the content. Only for what shows or
    /// changes it; whether something could get lost is another question, see
    /// [`Tab::is_locked`].
    pub(super) fn has_content(&self) -> bool {
        self.session.state() == SessionState::Open
    }

    /// Whether nothing of the database is in memory any more, and so nothing
    /// that could get lost. Everything that saves, tries again, closes or ends
    /// the program asks this and only this: a database whose content nobody
    /// may see can still have changes that the file does not have.
    pub(super) fn is_locked(&self) -> bool {
        // What is in an editor belongs to the content, also if there was not
        // enough memory to take it over before the lock.
        self.session.state() == SessionState::Locked && self.editor.is_none()
    }

    /// Whether the content is gone from the screen and out of reach, but its
    /// changes still wait for a place to be saved to.
    pub(super) fn is_waiting(&self) -> bool {
        !self.is_locked() && !self.has_content()
    }

    /// Whether somebody is just proving that they may see a hidden database.
    pub(super) fn is_being_revealed(&self) -> bool {
        self.is_waiting() && self.unlock.is_running()
    }

    /// The page for the state of the database. It is derived and not stored,
    /// so a locked database cannot show its content by mistake.
    pub(super) fn page(&self) -> Page {
        if !self.has_content() {
            Page::Unlock
        } else if self.view.is_settings_open {
            Page::DatabaseSettings
        } else if self.editor.is_some() {
            Page::EntryEditor
        } else if self.history.is_some() {
            Page::History
        } else {
            Page::Main
        }
    }

    /// The selected entry.
    pub(super) fn entry(&self) -> Option<Uuid> {
        self.view.entry
    }

    /// Forgets everything that shows the content.
    pub(super) fn forget_view(&mut self) {
        self.view = View::default();
        self.history = None;
        self.pictures = Pictures::default();
        self.outgoing.clear();
    }

    /// Forgets everything that comes from the content of the database.
    pub(super) fn forget_content(&mut self) {
        self.forget_view();
        self.editor = None;
        self.hidden_for = None;
        self.unsaved_since = None;
        self.has_finished_change = false;
        self.leaving = None;
        self.at_the_end = None;
        self.saving.forget();
        self.sync = Syncing::default();
    }

    /// Takes the attachment out for which a file was chosen.
    pub(super) fn take_outgoing(&mut self, number: u64) -> Option<Attachment> {
        let place = self.outgoing.iter().position(|(own, _)| *own == number)?;
        Some(self.outgoing.swap_remove(place).1)
    }
}
