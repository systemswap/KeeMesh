//! The next step back (UI-22, UI-28).
//!
//! Escape, the arrow in the bar of the compact layout and the gesture of a
//! phone all mean the same, and this is the only place that decides what it
//! is. A page or a dialog never decides that for itself.

use slint::ComponentHandle;

use super::{
    Desk, Handle, Place, connect,
    dialogs::OpenDialog,
    tab::{Tab, TabId},
};
use crate::generated::{Answer, CompactMenu, MainWindow, Page, Shell};

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<Shell>();
        on_back => |desk| desk.go_back();
    }
}

/// What a step back closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Calendar,
    Question,
    Path,
    IconName,
    Menu,
    Dialog,
    Editor(TabId),
    History(TabId),
    Entry(TabId),
    /// To the group around the one that is shown.
    Folder(TabId),
    Search(TabId),
    Unlocking(TabId),
    NewDatabase,
    /// To the list of the sections.
    PreferencesSection,
    Preferences,
    DatabaseSettings(TabId),
    /// To the start page.
    Start,
    /// To the database that was shown before the start page.
    Database(TabId),
}

impl Desk {
    /// Goes one step back. What has been entered is not lost: the user is
    /// asked about it first, and that question is the step then.
    ///
    /// Returns whether there was a step. If not, a phone leaves the program.
    pub(super) fn go_back(&mut self) -> bool {
        let Some(step) = self.step_back() else {
            return false;
        };
        match step {
            Step::Calendar => self.calendar = None,
            Step::Question => self.answered(Answer::Back),
            Step::Path => self.cancel_path(),
            Step::IconName => self.close_icon_name(),
            Step::Dialog if matches!(self.open_dialog, OpenDialog::Generator(_)) => {
                self.close_generator();
            }
            Step::Dialog if self.is_inside_setup() => self.setup_back(),
            Step::Dialog => self.close_dialog(),
            Step::Menu => self.compact_menu = CompactMenu::None,
            Step::Editor(id) => self.cancel_editor(id),
            Step::History(id) => self.close_history(id),
            Step::Entry(id) => self.close_entry_page(id),
            Step::Folder(id) => self.leave_folder(id),
            Step::Search(id) => self.close_search(id),
            Step::Unlocking(id) => {
                if let Some(tab) = self.tab_mut(id) {
                    tab.unlock.cancel();
                }
            }
            Step::NewDatabase => self.cancel_new_database(),
            Step::PreferencesSection => self.preferences_section = None,
            Step::Preferences => self.close_preferences(),
            Step::DatabaseSettings(id) => self.close_database_settings(id),
            Step::Start => {
                // One more step leaves the program and does not lead in a
                // circle.
                self.came_from = None;
                self.place = Place::Start;
            }
            Step::Database(id) => self.show_tab(id),
        }
        true
    }

    /// The next step: what lies on top of everything else.
    fn step_back(&self) -> Option<Step> {
        if self.calendar.is_some() {
            return Some(Step::Calendar);
        }
        if !self.questions.is_empty() {
            return Some(Step::Question);
        }
        if self.path_request.is_some() {
            return Some(Step::Path);
        }
        if self.icon_naming.is_some() {
            return Some(Step::IconName);
        }
        // The menu of an icon in a dialog. No other one is open together with
        // a dialog.
        if self.compact_menu != CompactMenu::None {
            return Some(Step::Menu);
        }
        if !matches!(self.open_dialog, OpenDialog::None) {
            return Some(Step::Dialog);
        }
        self.step_from_the_page()
    }

    /// Whether something lies above the page that the user has to answer or
    /// to close.
    pub(super) fn is_asking(&self) -> bool {
        self.is_asking_above_dialog() || !matches!(self.open_dialog, OpenDialog::None)
    }

    /// The same without the dialog in which an icon can be chosen.
    pub(super) fn is_asking_above_dialog(&self) -> bool {
        !self.questions.is_empty() || self.path_request.is_some() || self.icon_naming.is_some()
    }

    /// Whether a step leads from this page to another one.
    pub(super) fn has_page_before(&self) -> bool {
        self.step_from_the_page().is_some()
    }

    /// The step that leads away from the page.
    fn step_from_the_page(&self) -> Option<Step> {
        match self.page() {
            Page::EntryEditor => self.usable_tab().map(Step::Editor),
            Page::History => self.usable_tab().map(Step::History),
            Page::Preferences if self.is_compact && self.preferences_section.is_some() => {
                Some(Step::PreferencesSection)
            }
            Page::Preferences => Some(Step::Preferences),
            Page::DatabaseSettings => self.usable_tab().map(Step::DatabaseSettings),
            // In the wide layout everything else is in view at the same time:
            // the search, the tabs, the buttons.
            page if self.is_compact => self.step_in_compact(page),
            _ => None,
        }
    }

    /// The same for what is a page of its own only in the compact layout.
    fn step_in_compact(&self, page: Page) -> Option<Step> {
        let id = self.current_tab();
        let tab = id.and_then(|id| self.tab(id));
        match page {
            Page::Entry => id.map(Step::Entry),
            Page::Main if tab.is_some_and(Tab::is_searching) => id.map(Step::Search),
            Page::Main if tab.is_some_and(Tab::is_in_folder) => id.map(Step::Folder),
            Page::Unlock if tab.is_some_and(|tab| tab.unlock.is_running()) => {
                id.map(Step::Unlocking)
            }
            Page::Unlock => Some(Step::Start),
            Page::NewDatabase => Some(Step::NewDatabase),
            Page::Start => {
                let before = self.came_from.filter(|id| self.tab(*id).is_some());
                before.map(Step::Database)
            }
            _ => None,
        }
    }
}
