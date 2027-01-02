//! The dialog about supporting KeeMesh, and the moment at which it comes by itself
//! (UI-59, UI-60).

use keemesh_platform::WebAddress;
use slint::ComponentHandle;

use super::{Desk, Handle, connect, dialogs::OpenDialog, tab::TabId};
use crate::{
    generated::{CompactMenu, MainWindow, Page, Support},
    presenter::invitation,
};

/// The page for donations to the author of KeeMesh. The program only hands it to the
/// browser, and only when the user wants that (G-08).
pub(super) const DONATION_PAGE: &str = "https://ko-fi.com/systemswap";

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<Support>();
        on_open => |desk| desk.open_support();
        on_open_page => |desk| desk.open_donation_page();
    }
}

impl Desk {
    fn open_support(&mut self) {
        if !self.is_asking() {
            self.open_dialog = OpenDialog::Support;
            self.has_shown_support = true;
        }
    }

    /// The user wants to support the program. The browser opens the page, and the
    /// program does not ask by itself for a long time.
    fn open_donation_page(&mut self) {
        if !matches!(self.open_dialog, OpenDialog::Support) {
            return;
        }
        self.open_dialog = OpenDialog::None;
        if let Some(today) = self.today() {
            invitation::note_support(&mut self.config, today);
            self.save_config();
        }
        self.open_address(WebAddress::new(DONATION_PAGE));
    }

    /// The user has closed an editor with a change. If the file has it a moment later,
    /// the program may ask for support.
    pub(super) fn note_finished_change(&mut self, id: TabId) {
        if let Some(tab) = self.tab_mut(id) {
            tab.has_finished_change = !tab.session.is_saved();
        }
    }

    /// The user has begun something else, such as a search. In the middle of it nobody is
    /// asked for support, even if the change before it is only now in the file.
    pub(super) fn forget_finished_change(&mut self, id: TabId) {
        if let Some(tab) = self.tab_mut(id) {
            tab.has_finished_change = false;
        }
    }

    /// Shows the dialog by itself if it is time for it. Called after each save that
    /// has succeeded: nothing else is a moment at which the user has just finished
    /// something and nothing of it can get lost.
    ///
    /// The day is noted before there is an answer. So it also counts if the dialog goes
    /// with a lock or with the end of the program.
    pub(super) fn invite_if_due(&mut self, id: TabId) {
        let Some(tab) = self.tab_mut(id).filter(|tab| tab.session.is_saved()) else {
            return;
        };
        // If something is in the way now, the moment is over. It is not made up for.
        if !std::mem::take(&mut tab.has_finished_change) || !self.can_invite(id) {
            return;
        }
        let Some(today) = self.today() else { return };
        if invitation::is_due(&self.config, today) {
            invitation::note_invitation(&mut self.config, today);
            self.save_config();
            self.open_support();
        }
    }

    /// Whether the user sees the list or the page of an entry of this database and is
    /// in the middle of nothing. Whoever has seen the dialog since the start of the
    /// program is not asked again.
    fn can_invite(&self, id: TabId) -> bool {
        let Some(tab) = self.tab(id) else {
            return false;
        };
        !self.has_shown_support
            && self.usable_tab() == Some(id)
            && matches!(self.page(), Page::Main | Page::Entry)
            && !self.is_asking()
            && self.file_dialogs == 0
            && self.compact_menu == CompactMenu::None
            && tab.leaving.is_none()
            && tab.view.dragged.is_none()
            && tab.relocation.moving.is_none()
            // The sync waits for an answer of the user (SYNC-29).
            && tab.sync.told.is_empty()
    }
}
