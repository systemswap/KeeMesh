//! The frame around the pages: tabs, messages, the clock.

use std::{path::PathBuf, time::Duration};

use keemesh_core::model::Time;
use keemesh_platform::Moment;
use keemesh_service::{FileState, Occasion};
use slint::{ComponentHandle, SharedString};

use super::{
    Desk, Handle, Place, connect,
    convert::int,
    questions::{Pending, Subject},
    tab::TabId,
};
use crate::{
    generated::{
        AttachmentRow, Browser, CalendarDay, Choice, CodeRow, ComparedPart, CostRow, DatabaseRow,
        DatePicker, DetailField, Details, EditedField, EntryEditor, EntryRow, Generator, History,
        IconList, IconPicker, IconRemoval, IconRow, ImportNote, MainWindow, MenuEntry, NamedIcon,
        Notice, Page, Preferences, Question, Shell, StartPage, TabInfo, TargetGroup, Topic,
        TreeRow, Unlock, Unwatched, VersionRow,
    },
    rows::Rows,
};

/// How long a look at the file on the disk counts (DB-09).
const LOOK_AGAIN_AFTER: Duration = Duration::from_secs(10);

/// The lists of the window.
pub(super) struct Lists {
    pub(super) tabs: Rows<TabInfo>,
    pub(super) notices: Rows<Notice>,
    pub(super) databases: Rows<DatabaseRow>,
    pub(super) costs: Rows<CostRow>,
    pub(super) unwatched: Rows<Unwatched>,
    pub(super) tree: Rows<TreeRow>,
    pub(super) entries: Rows<EntryRow>,
    pub(super) group_menu: Rows<MenuEntry>,
    pub(super) entry_menu: Rows<MenuEntry>,
    pub(super) main_menu: Rows<MenuEntry>,
    pub(super) fields: Rows<DetailField>,
    pub(super) tags: Rows<SharedString>,
    pub(super) attachments: Rows<AttachmentRow>,
    pub(super) codes: Rows<CodeRow>,
    pub(super) edited_fields: Rows<EditedField>,
    pub(super) edited_attachments: Rows<AttachmentRow>,
    pub(super) picked_icons: Rows<NamedIcon>,
    pub(super) built_in_icons: Rows<i32>,
    pub(super) picker_notes: Rows<ImportNote>,
    pub(super) replacements: Rows<NamedIcon>,
    pub(super) icon_databases: Rows<Choice>,
    pub(super) icon_rows: Rows<IconRow>,
    pub(super) icon_notes: Rows<ImportNote>,
    pub(super) versions: Rows<VersionRow>,
    pub(super) compared: Rows<ComparedPart>,
    pub(super) target_groups: Rows<TreeRow>,
    pub(super) days: Rows<CalendarDay>,
    pub(super) character_groups: Rows<bool>,
}

impl Lists {
    pub(super) fn new(window: &MainWindow) -> Self {
        let lists = Self {
            tabs: Rows::new(),
            notices: Rows::new(),
            databases: Rows::new(),
            costs: Rows::new(),
            unwatched: Rows::new(),
            tree: Rows::new(),
            entries: Rows::new(),
            group_menu: Rows::new(),
            entry_menu: Rows::new(),
            main_menu: Rows::new(),
            fields: Rows::new(),
            tags: Rows::new(),
            attachments: Rows::new(),
            codes: Rows::new(),
            edited_fields: Rows::new(),
            edited_attachments: Rows::new(),
            picked_icons: Rows::new(),
            built_in_icons: Rows::new(),
            picker_notes: Rows::new(),
            replacements: Rows::new(),
            icon_databases: Rows::new(),
            icon_rows: Rows::new(),
            icon_notes: Rows::new(),
            versions: Rows::new(),
            compared: Rows::new(),
            target_groups: Rows::new(),
            days: Rows::new(),
            character_groups: Rows::new(),
        };
        let shell = window.global::<Shell>();
        shell.set_tabs(lists.tabs.model());
        shell.set_notices(lists.notices.model());
        window
            .global::<StartPage>()
            .set_databases(lists.databases.model());
        window.global::<Unlock>().set_costs(lists.costs.model());
        window
            .global::<Preferences>()
            .set_unwatched(lists.unwatched.model());
        let browser = window.global::<Browser>();
        browser.set_tree(lists.tree.model());
        browser.set_entries(lists.entries.model());
        browser.set_group_menu(lists.group_menu.model());
        browser.set_entry_menu(lists.entry_menu.model());
        browser.set_main_menu(lists.main_menu.model());
        let details = window.global::<Details>();
        details.set_fields(lists.fields.model());
        details.set_tags(lists.tags.model());
        details.set_attachments(lists.attachments.model());
        details.set_codes(lists.codes.model());
        let editor = window.global::<EntryEditor>();
        editor.set_fields(lists.edited_fields.model());
        editor.set_attachments(lists.edited_attachments.model());
        let picker = window.global::<IconPicker>();
        picker.set_own(lists.picked_icons.model());
        picker.set_built_in(lists.built_in_icons.model());
        picker.set_notes(lists.picker_notes.model());
        window
            .global::<IconRemoval>()
            .set_replacements(lists.replacements.model());
        let icons = window.global::<IconList>();
        icons.set_databases(lists.icon_databases.model());
        icons.set_rows(lists.icon_rows.model());
        icons.set_notes(lists.icon_notes.model());
        let history = window.global::<History>();
        history.set_versions(lists.versions.model());
        history.set_parts(lists.compared.model());
        window.global::<DatePicker>().set_days(lists.days.model());
        window
            .global::<TargetGroup>()
            .set_groups(lists.target_groups.model());
        window
            .global::<Generator>()
            .set_groups(lists.character_groups.model());
        lists
    }
}

/// What the window shows now, to know what has to be cleared when it shows
/// something else.
#[derive(Default)]
pub(super) struct Shown {
    pub(super) page: Page,
    pub(super) tab: Option<TabId>,
    /// The state of the tree and of the list, see `View`. 0: not shown.
    pub(super) tree: u64,
    pub(super) list: u64,
    /// The editor whose texts are in the fields.
    pub(super) editor: u64,
    /// The question, and how many there were before it.
    pub(super) question: Option<(Question, Subject)>,
    pub(super) questions: i32,
}

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<Shell>();
        on_select_tab => |desk, index| desk.select_tab(index);
        on_close_tab => |desk, index| desk.close_tab(index);
        on_show_start => |desk| desk.go_to(Place::Start);
        on_close_notice => |desk, index| desk.close_notice(index);
        on_open_notice_file => |desk, index| desk.open_notice_file(index);
        on_retry_save => |desk| desk.retry_current_save();
        on_save_copy => |desk| desk.save_copy();
        on_discard_changes => |desk| desk.ask_to_discard();
        on_clear_clipboard => |desk| desk.clear_clipboard();
        on_close_dialog => |desk| desk.close_dialog();
        on_tick => |desk| desk.tick();
    }
    // Called for every movement of the mouse, and it changes nothing that is
    // shown.
    let handle = handle.clone();
    window.global::<Shell>().on_activity(move || {
        if let Some(desk) = handle.0.upgrade()
            && let Ok(mut desk) = desk.try_borrow_mut()
        {
            desk.activity();
        }
    });
}

/// Whether the tree is there. What is beside it changes: the list, the editor
/// or the history (UI-12).
fn has_tree(page: Page) -> bool {
    matches!(page, Page::Main | Page::EntryEditor | Page::History)
}

/// Whether a message is still of use when the database is locked. It must not
/// contain anything from the content.
pub(super) fn outlives_lock(topic: Topic) -> bool {
    matches!(
        topic,
        Topic::SavedBeside | Topic::Recreated | Topic::CopySaved | Topic::CopyFailed
    )
}

impl Desk {
    /// Gives the window the state of the page that it shows.
    pub(super) fn show(&mut self) {
        let window = self.window();
        let page = match self.place {
            Place::Start => Page::Start,
            Place::NewDatabase => Page::NewDatabase,
            Place::Preferences => Page::Preferences,
            Place::Tab(id) => self.tab(id).map_or(Page::Start, super::Tab::page),
        };
        let tab = self.current_tab();
        if (self.shown.page, self.shown.tab) != (page, tab) {
            self.clear_page(&window, self.shown.page);
            if self.shown.tab != tab || !has_tree(page) {
                self.clear_tree(&window);
            }
            self.secrets.clear();
            // As long as the same database is shown, the caret can be needed
            // where it is: in the search, which closes the editor. An editor
            // has a field of its own that takes the keyboard.
            let is_another = self.shown.tab != tab && page != Page::EntryEditor;
            if is_another || !has_tree(page) {
                window.invoke_forget_typed_text(self.shown.page == page);
            }
            (self.shown.page, self.shown.tab) = (page, tab);
            if page == Page::Start {
                self.look_for_files();
            }
        }
        if has_tree(page) {
            self.show_tree(&window);
        }
        match page {
            Page::Start => self.show_start_page(),
            Page::NewDatabase => self.show_new_database(&window),
            Page::Unlock => self.show_unlock(&window),
            Page::Main => self.show_list(&window),
            Page::EntryEditor => self.show_editor(&window),
            Page::History => self.show_history(&window),
            Page::Preferences => self.show_preferences(&window),
        }
        self.show_frame(&window, page);
        self.secrets.show(&window);
        self.show_dialogs(&window);
        self.show_questions(&window);
        self.show_calendar(&window);
        self.load_pictures();
    }

    /// Removes what a page has shown. A page that is not shown keeps nothing,
    /// above all not after locking (SEC-03).
    fn clear_page(&mut self, window: &MainWindow, page: Page) {
        match page {
            Page::Main => self.clear_list(window),
            Page::EntryEditor => self.clear_editor(window),
            Page::History => self.clear_history(window),
            Page::Preferences => self.show_icon_list(window),
            _ => {}
        }
    }

    fn show_frame(&mut self, window: &MainWindow, page: Page) {
        let shell = window.global::<Shell>();
        let is_by_hand = !self.config.settings.save_automatically;
        self.lists.tabs.set(
            self.tabs
                .iter()
                .map(|tab| TabInfo {
                    title: tab.name.as_str().into(),
                    locked: !tab.has_content(),
                    // With automatic saving the short time until the file is
                    // written is not worth a mark.
                    unsaved: is_by_hand && !tab.session.is_saved(),
                    failed: tab.saving.failure().is_some(),
                })
                .collect(),
        );
        let notices = self.shown_notices();
        self.lists.notices.set(notices);
        let current = self.current_tab();
        let place = self.tabs.iter().position(|tab| Some(tab.id) == current);
        let now = self.now();
        let tab = current.and_then(|id| self.tab(id));
        shell.set_current_tab(place.map_or(-1, int));
        shell.set_window_title(match tab {
            Some(tab) => format!("{} – KeeMesh", tab.name).into(),
            None => "KeeMesh".into(),
        });
        shell.set_saves_by_hand(is_by_hand);
        shell.set_unsaved(tab.is_some_and(|tab| !tab.session.is_saved()));
        shell.set_saving(tab.is_some_and(|tab| tab.saving.is_running()));
        let left = self.clipboard.remaining(now);
        // Rounded up: at "0" the clipboard is empty.
        let seconds = left.map_or(0, |left| left.as_millis().div_ceil(1000));
        shell.set_clipboard_seconds(i32::try_from(seconds).unwrap_or(i32::MAX));
        let total = self.config.settings.clear_clipboard_after_seconds;
        shell.set_clipboard_total(i32::try_from(total).unwrap_or(i32::MAX));
        shell.set_needs_tick(left.is_some() || !self.tabs.is_empty() || page == Page::NewDatabase);
        shell.set_page(page);
    }

    /// The database whose messages are shown: that of the page, or the one
    /// whose icons are managed in the settings.
    pub(super) fn noticed_tab(&self) -> Option<TabId> {
        self.current_tab().or_else(|| self.database_of_icons())
    }

    /// The messages above the page: those of the program, then those of the
    /// database that is shown.
    fn shown_notices(&self) -> Vec<Notice> {
        let mut notices = self.notices.clone();
        let Some(tab) = self.noticed_tab().and_then(|id| self.tab(id)) else {
            return notices;
        };
        // The page of a hidden database says it itself.
        if tab.has_content() {
            if let Some(code) = tab.saving.failure() {
                notices.push(Notice {
                    topic: Topic::SaveFailed,
                    error: code.into(),
                    ..Notice::default()
                });
            }
            if tab.session.is_read_only() {
                notices.push(Notice {
                    topic: Topic::ReadOnly,
                    ..Notice::default()
                });
            }
        }
        notices.extend(tab.notices.iter().cloned());
        notices
    }

    /// Where the message in this row is kept: among those of the program or
    /// of the database.
    fn notice_at(&mut self, index: i32) -> Option<(&mut Vec<Notice>, usize)> {
        let wanted = self
            .shown_notices()
            .get(usize::try_from(index).ok()?)?
            .clone();
        if let Some(place) = self.notices.iter().position(|notice| *notice == wanted) {
            return Some((&mut self.notices, place));
        }
        let tab = self.noticed_tab()?;
        let notices = &mut self.tab_mut(tab)?.notices;
        let place = notices.iter().position(|notice| *notice == wanted)?;
        Some((notices, place))
    }

    fn close_notice(&mut self, index: i32) {
        let Some((notices, place)) = self.notice_at(index) else {
            return;
        };
        let notice = notices.remove(place);
        if notice.topic == Topic::Rescued
            && let Some(tab) = self.noticed_tab().and_then(|id| self.tab(id))
        {
            // The user knows of the file now. It stays where it is.
            let path = tab.session.path().to_owned();
            self.config
                .forget_rescue(&path, &PathBuf::from(notice.second.as_str()));
            self.save_config();
        }
    }

    fn open_notice_file(&mut self, index: i32) {
        if let Some((notices, place)) = self.notice_at(index) {
            let path = PathBuf::from(notices[place].second.as_str());
            self.open_database(path);
        }
    }

    /// Tells the user why something that they wanted has not happened.
    pub(super) fn report<T>(&mut self, id: TabId, result: Result<T, &'static str>) {
        if let Err(code) = result {
            self.report_problem(Some(id), code);
        }
    }

    /// Shows the code of an error until the user closes it.
    pub(super) fn report_problem(&mut self, id: Option<TabId>, code: &str) {
        let notice = Notice {
            topic: Topic::ActionFailed,
            error: code.into(),
            ..Notice::default()
        };
        self.notify(id, notice);
    }

    /// Adds a message, unless the same one is there already.
    pub(super) fn notify(&mut self, id: Option<TabId>, notice: Notice) {
        let notices = match id.and_then(|id| self.tabs.iter_mut().find(|tab| tab.id == id)) {
            Some(tab) => &mut tab.notices,
            None => &mut self.notices,
        };
        if !notices.contains(&notice) {
            notices.push(notice);
        }
    }

    pub(super) fn go_to(&mut self, place: Place) {
        self.place = place;
    }

    pub(super) fn show_tab(&mut self, id: TabId) {
        self.place = Place::Tab(id);
    }

    fn select_tab(&mut self, index: i32) {
        let tab = usize::try_from(index)
            .ok()
            .and_then(|index| self.tabs.get(index));
        if let Some(id) = tab.map(|tab| tab.id) {
            self.show_tab(id);
        }
    }

    /// Selects the tab next to the present one, around the ends.
    pub(super) fn step_tab(&mut self, is_forward: bool) {
        let count = self.tabs.len();
        let current = self.current_tab();
        let place = self.tabs.iter().position(|tab| Some(tab.id) == current);
        let next = match place {
            Some(place) if is_forward => (place + 1) % count,
            Some(place) => (place + count - 1) % count,
            None => 0,
        };
        self.select_tab(int(next));
    }

    fn close_tab(&mut self, index: i32) {
        let tab = usize::try_from(index)
            .ok()
            .and_then(|index| self.tabs.get(index));
        if let Some(id) = tab.map(|tab| tab.id) {
            self.leave(id, Occasion::Close);
        }
    }

    fn retry_current_save(&mut self) {
        if let Some(id) = self.noticed_tab() {
            self.retry_save(id);
        }
    }

    fn ask_to_discard(&mut self) {
        if let Some(id) = self.noticed_tab() {
            self.ask(Pending::about(Question::DiscardChanges, Subject::Tab(id)));
        }
    }

    fn clear_clipboard(&mut self) {
        let _ = self.clipboard.clear();
    }

    /// The user has moved the mouse or pressed a key.
    fn activity(&mut self) {
        let now = self.now();
        self.auto_lock.activity(now);
        self.look_at_file(now);
    }

    /// Looks whether another program has changed the file (DB-09). Whoever
    /// comes back to the window moves the mouse first, so this is the moment
    /// in which it comes to the foreground.
    fn look_at_file(&mut self, now: Moment) {
        let Some(id) = self.usable_tab() else { return };
        let Some(tab) = self.tab_mut(id) else { return };
        let is_new = tab
            .view
            .looked_at
            .is_none_or(|at| now.since(at) >= LOOK_AGAIN_AFTER);
        if !is_new || tab.saving.is_running() {
            return;
        }
        tab.view.looked_at = Some(now);
        let Some(job) = tab.session.look_job() else {
            return;
        };
        self.jobs.run(
            move || job.run(),
            move |desk, result| {
                let is_changed = matches!(result, Some(Ok(FileState::Changed)));
                // A save that has ended in the meantime has looked itself.
                let is_open = desk
                    .tab(id)
                    .is_some_and(|tab| tab.has_content() && !tab.saving.is_running());
                if is_changed && is_open {
                    let notice = Notice {
                        topic: Topic::ChangedOutside,
                        ..Notice::default()
                    };
                    desk.notify(Some(id), notice);
                }
            },
        );
    }

    /// Once a second, as long as something depends on the time.
    fn tick(&mut self) {
        let now = self.now();
        // An error comes again at the next tick.
        let _ = self.clipboard.tick(now);
        if self.auto_lock.is_due(now) {
            // One that has been locked by the time already waits for its save.
            let is_attended = |tab: &super::Tab| tab.leaving.is_none_or(Occasion::is_attended);
            let is_open =
                |tab: &super::Tab| tab.unlock.is_running() || !tab.is_locked() && is_attended(tab);
            if self.tabs.iter().any(is_open) || self.new_database.will_open() {
                self.lock_all(Occasion::AutoLock);
            }
            if !self.tabs.iter().any(super::Tab::has_content) {
                self.secrets.clear();
                self.auto_lock.restart(now);
            }
        }
        self.retry_saves(now);
        self.expire(Time::now());
    }
}
