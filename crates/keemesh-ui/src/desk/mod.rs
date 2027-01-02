//! Takes what the user does in the window and shows what follows from it.
//!
//! The [`Desk`] holds the state of the user interface: which databases are
//! open, what is selected, what has been typed. The window only draws. After
//! every action the desk gives the window the whole state of the page that is
//! shown, see [`Desk::show`]; what has not changed costs nothing. So there is
//! no action that could forget to update something.
//!
//! Every change to a database goes one way: [`Desk::change`], then the save
//! that `keemesh-service` asks for (`saving.rs`).

mod back;
mod browse;
mod calendar;
mod central;
mod central_setup;
mod central_setup_view;
mod commands;
mod compact;
mod conversion;
mod convert;
mod details;
mod dialogs;
mod editor;
mod editor_input;
mod entered;
mod events;
mod file_names;
mod files;
mod findings;
mod folder;
mod folder_choice;
mod former;
mod forms;
mod further_start;
mod generator;
mod groups;
mod history;
mod icon_files;
mod icon_list;
mod icon_menu;
mod icon_name;
mod icon_picker;
mod icon_removal;
mod icon_replacement;
mod leaving;
mod lists;
mod load;
mod menus;
mod messages;
mod ordering;
mod outside;
mod pictures;
mod preferences;
mod questions;
mod relocate;
mod removal;
mod saving;
mod secrets;
mod server_folders;
mod server_login;
mod setup_dialog;
mod shell;
mod similar_names;
mod start;
mod support;
mod switching;
mod sync;
mod tab;
mod target;
mod tree;
mod typed_path;
mod unlock;
mod view;

use std::{
    cell::RefCell,
    collections::VecDeque,
    path::PathBuf,
    rc::{Rc, Weak},
    sync::Arc,
};

use keemesh_core::model::Time;
use keemesh_platform::{AppPaths, FileDialog, Moment, Trash, WebAddress};
use keemesh_service::{
    AutoLock, SecretClipboard,
    config::{Config, ConfigStore},
    file_name,
    sync::SignIns,
};
use slint::ComponentHandle;

use self::{
    calendar::Calendar,
    dialogs::OpenDialog,
    events::Announced,
    former::AboutFormer,
    further_start::Awaited,
    icon_list::IconList,
    icon_name::IconNameDialog,
    icon_removal::IconRemoval,
    icon_replacement::IconReplacement,
    lists::Lists,
    questions::{Pending, Subject},
    removal::Doomed,
    secrets::Secrets,
    shell::Shown,
    start::NewDatabase,
    tab::{Tab, TabId},
    typed_path::PathRequest,
};
use crate::{
    generated::{
        CompactMenu, ErrorTexts, MainWindow, Notice, PreferencesSection, Question, Shell, Support,
    },
    jobs::Jobs,
    presenter::date::DateForm,
    system::{BringToFront, LocalTime, System},
};

/// What the window shows apart from dialogs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Start,
    NewDatabase,
    Preferences,
    Tab(TabId),
}

/// The state of the user interface.
pub(crate) struct Desk {
    window: slint::Weak<MainWindow>,
    jobs: Jobs<Self>,

    paths: AppPaths,
    clipboard: SecretClipboard,
    /// The database that was shown when something was copied.
    copied_from: Option<TabId>,
    dialog: Arc<dyn FileDialog>,
    trash: Arc<dyn Trash>,
    /// The passwords for the servers with the central files.
    sign_ins: Arc<SignIns>,
    open_address: fn(&WebAddress) -> std::io::Result<()>,
    bring_to_front: BringToFront,
    clock: Box<dyn Fn() -> Moment>,
    date: Box<dyn Fn() -> Time>,
    local_time: Box<dyn LocalTime>,
    system_language: Option<String>,

    store: ConfigStore,
    config: Config,
    /// Writes of the configuration that have not ended yet.
    config_jobs: usize,
    /// Copies and attachments that are being written, and pictures that are
    /// being read for a database.
    exports: usize,
    /// Dialogs of the system for files that are open.
    file_dialogs: usize,
    auto_lock: AutoLock,
    announced: Announced,

    tabs: Vec<Tab>,
    next_tab: u64,
    next_editor: u64,
    next_outgoing: u64,
    place: Place,
    /// Where the settings were opened from.
    place_before: Place,
    /// The database that was shown before the start page.
    came_from: Option<TabId>,
    /// Which of the two layouts is shown (UI-02).
    is_compact: bool,
    /// The menu of the compact layout that is open.
    compact_menu: CompactMenu,
    new_database: NewDatabase,
    /// The listed files that were not there when the start page was opened.
    missing: Vec<PathBuf>,
    secrets: Secrets,

    /// Messages that belong to no database.
    notices: Vec<Notice>,
    open_dialog: OpenDialog,
    /// Whether the dialog about supporting KeeMesh was open since the start.
    has_shown_support: bool,
    /// Another name for an icon. This dialog lies above the open one, which
    /// can be the form with the icon.
    icon_naming: Option<IconNameDialog>,
    /// The calendar beside a field for a date, while it is open.
    calendar: Option<Calendar>,
    path_request: Option<PathRequest>,
    /// What another start of the program has asked for in the meantime.
    awaited: Option<Awaited>,
    /// The questions to the user, the open one first.
    questions: VecDeque<Pending>,
    /// The file that the open question is about.
    doomed: Option<Doomed>,
    /// The former file of a database, for the question about it.
    former: AboutFormer,
    /// The icons that the open question is about.
    icon_removal: Option<IconRemoval>,
    /// The picture that the open question is about.
    icon_replacement: Option<IconReplacement>,
    /// The open section of the settings. Without one the compact layout shows
    /// the list of them, and the wide one the first of them beside the list.
    preferences_section: Option<PreferencesSection>,
    icon_list: IconList,
    /// Whether the program ends as soon as every database is settled.
    is_quitting: bool,
    /// When the user has asked for that the last time.
    quits_since: Option<Moment>,
    /// Whether everything is settled and only the configuration is written.
    has_quit: bool,

    lists: Lists,
    shown: Shown,
}

/// The desk for the functions that the window calls.
#[derive(Clone)]
pub(crate) struct Handle(Weak<RefCell<Desk>>);

impl Handle {
    /// Acts on the desk and shows the result.
    fn with<R: Default>(&self, act: impl FnOnce(&mut Desk) -> R) -> R {
        let Some(desk) = self.0.upgrade() else {
            return R::default();
        };
        // Slint never calls back while a property is set, so the desk is free.
        let Ok(mut desk) = desk.try_borrow_mut() else {
            debug_assert!(false, "the window calls back while the desk works");
            return R::default();
        };
        let result = act(&mut desk);
        desk.take_held_results();
        desk.give_up_former();
        desk.ask_about_conversion();
        desk.go_on_with_formers();
        desk.show_awaited();
        desk.show();
        desk.let_the_system_go_on();
        result
    }
}

/// Connects callbacks of a Slint global with the desk: each one gets the desk
/// and its own arguments.
macro_rules! connect {
    ($handle:expr, $global:expr; $($on:ident => |$desk:ident $(, $argument:ident)*| $body:expr;)*) => {
        $({
            let handle = $handle.clone();
            $global.$on(move |$($argument),*| handle.with(|$desk| $body));
        })*
    };
}
use connect;

impl Desk {
    /// Reads the configuration and connects the window.
    pub(crate) fn start(window: &MainWindow, system: System) -> Rc<RefCell<Self>> {
        let frame = window.global::<Shell>();
        frame.set_version(env!("CARGO_PKG_VERSION").into());
        frame.set_repository(shell::shown_repository().into());
        window
            .global::<Support>()
            .set_page(support::DONATION_PAGE.into());
        window
            .global::<ErrorTexts>()
            .set_forbidden_characters(file_name::listed(&file_name::FORBIDDEN).into());
        let (store, config, notice) = ConfigStore::open(&system.paths);
        let weak = window.as_weak();
        let jobs = Jobs::new(move || {
            // Without an event loop, as in tests, the results are fetched.
            let _ = weak.upgrade_in_event_loop(|window| window.invoke_job_ended());
        });
        let now = (system.clock)();
        let mut desk = Self {
            window: window.as_weak(),
            jobs,
            paths: system.paths,
            clipboard: SecretClipboard::new(system.clipboard),
            copied_from: None,
            dialog: system.dialog,
            trash: system.trash,
            sign_ins: Arc::new(SignIns::new(system.secrets)),
            open_address: system.open_address,
            bring_to_front: system.bring_to_front,
            auto_lock: AutoLock::new(config.settings.lock_after_minutes, now),
            clock: system.clock,
            date: system.date,
            local_time: system.local_time,
            system_language: system.language,
            store,
            config,
            config_jobs: 0,
            exports: 0,
            file_dialogs: 0,
            announced: Announced::default(),
            tabs: Vec::new(),
            next_tab: 0,
            next_editor: 0,
            next_outgoing: 0,
            place: Place::Start,
            place_before: Place::Start,
            came_from: None,
            is_compact: false,
            compact_menu: CompactMenu::None,
            new_database: NewDatabase::default(),
            missing: Vec::new(),
            secrets: Secrets::new(),
            notices: Vec::new(),
            open_dialog: OpenDialog::None,
            has_shown_support: false,
            icon_naming: None,
            calendar: None,
            path_request: None,
            awaited: None,
            questions: VecDeque::new(),
            doomed: None,
            former: AboutFormer::default(),
            icon_removal: None,
            icon_replacement: None,
            preferences_section: None,
            icon_list: IconList::default(),
            is_quitting: false,
            quits_since: None,
            has_quit: false,
            lists: Lists::new(window),
            shown: Shown::default(),
        };
        desk.listen_to_the_system(system.events);
        desk.after_opening_the_config(notice);
        desk.apply_preferences();
        desk.restore_window();
        desk.look_for_files();
        desk.look_for_rescued();
        if !desk.config.knows_first_note {
            desk.ask(Pending::about(Question::FirstNote, Subject::Program));
        }
        desk.show();

        let desk = Rc::new(RefCell::new(desk));
        let handle = Handle(Rc::downgrade(&desk));
        connect! { handle, window;
            on_job_ended => |desk| desk.take_over_results();
            on_close_asked => |desk| desk.quit();
        }
        shell::connect(window, &handle);
        support::connect(window, &handle);
        back::connect(window, &handle);
        compact::connect(window, &handle);
        start::connect(window, &handle);
        secrets::connect(window, &handle);
        unlock::connect(window, &handle);
        commands::connect(window, &handle);
        browse::connect(window, &handle);
        tree::connect(window, &handle);
        ordering::connect(window, &handle);
        details::connect(window, &handle);
        editor_input::connect(window, &handle);
        history::connect(window, &handle);
        groups::connect(window, &handle);
        calendar::connect(window, &handle);
        target::connect(window, &handle);
        generator::connect(window, &handle);
        questions::connect(window, &handle);
        typed_path::connect(window, &handle);
        central::connect(window, &handle);
        central_setup::connect(window, &handle);
        server_folders::connect(window, &handle);
        load::connect(window, &handle);
        preferences::connect(window, &handle);
        icon_picker::connect(window, &handle);
        icon_removal::connect(window, &handle);
        icon_list::connect(window, &handle);
        icon_name::connect(window, &handle);
        // The window tells of every later change itself.
        handle.with(|desk| desk.set_layout(window.get_is_compact()));
        desk
    }

    /// Opens a file that was given when the program was started.
    pub(crate) fn open_at_start(&mut self, path: PathBuf) {
        self.open_database(path);
        self.show();
    }

    /// Gives the results of all jobs that have ended to those who wait for
    /// them.
    fn take_over_results(&mut self) {
        while let Some(take_over) = self.jobs.next() {
            take_over(self);
        }
        self.end_if_ready();
    }

    /// Whether a job still runs. For tests, which wait for it.
    #[cfg(all(test, unix))]
    pub(crate) fn is_busy(&self) -> bool {
        self.jobs.running() > 0
    }

    /// Waits for the next result and takes over only that one. For tests about
    /// what happens between two jobs.
    #[cfg(all(test, unix))]
    pub(crate) fn take_over_one(&mut self) {
        let take_over = loop {
            assert!(self.is_busy(), "no job is running");
            match self.jobs.next() {
                Some(take_over) => break take_over,
                None => std::thread::sleep(std::time::Duration::from_millis(1)),
            }
        };
        take_over(self);
        self.show();
    }

    /// Whether the program is about to end. For tests.
    #[cfg(all(test, unix))]
    pub(crate) fn has_quit(&self) -> bool {
        self.has_quit
    }

    fn window(&self) -> MainWindow {
        // The desk belongs to the window: every call comes from it.
        self.window.unwrap()
    }

    fn now(&self) -> Moment {
        (self.clock)()
    }

    fn is_german(&self) -> bool {
        preferences::is_german(
            self.config.settings.language,
            self.system_language.as_deref(),
        )
    }

    fn date_form(&self) -> DateForm {
        if self.is_german() {
            DateForm::German
        } else {
            DateForm::International
        }
    }

    fn tab(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|tab| tab.id == id)
    }

    fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|tab| tab.id == id)
    }

    /// The database that is shown.
    fn current_tab(&self) -> Option<TabId> {
        match self.place {
            Place::Tab(id) => Some(id),
            _ => None,
        }
    }

    /// The database that is shown, if the user can work with it. While the
    /// program ends, nothing can be changed any more.
    fn usable_tab(&self) -> Option<TabId> {
        if self.is_quitting {
            return None;
        }
        let id = self.current_tab()?;
        self.tab(id)?.has_content().then_some(id)
    }
}
