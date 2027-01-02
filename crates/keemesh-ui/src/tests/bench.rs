//! The whole program without the system of the user, and hands to use it.

use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        mpsc::{Sender, channel},
    },
    time::Duration,
};

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use keemesh_core::model::{Database, Time};
use keemesh_platform::{
    AppPaths, Handover, Moment, Request, StartMark, SystemNews, WebAddress,
    testing::{AnswerDialog, FolderTrash, MemoryClipboard, MemorySecrets, TestFolder},
};
use slint::{
    ComponentHandle, LogicalPosition, SharedString,
    platform::{Key, PointerEventButton, WindowEvent},
};

use super::{
    catalogue::{self, Catalogue},
    sample,
    stage::Stage,
};
use crate::{
    desk::Desk,
    generated::{
        Command, Commands, MainWindow, Metrics, Page, Preferences, Question, Questions, Shell,
    },
    presenter::date::{self, DateForm},
    system::{LocalTime, System},
};

/// How long a job may take before a test gives up.
///
/// The service derives one key at a time. On a computer that is busy with
/// something else, the jobs of all tests that run side by side can wait for
/// more than a minute until it is their turn.
const PATIENCE: Duration = Duration::from_secs(600);

/// Seconds. Longer than the time without activity after which the program
/// locks.
pub(super) const LONG: u64 = 6 * 60;

/// The rows of the list of the entries, for [`Bench::row`].
pub(super) const LIST: &str = "EntryRowView";
/// The rows of the tree.
pub(super) const TREE: &str = "TreeRowView";

/// A time zone without daylight saving time.
pub(super) struct TwoHoursAhead;

impl TwoHoursAhead {
    /// The date and the time now, in the international form.
    pub(super) fn minute() -> String {
        date::moment_text(Time::now(), DateForm::International, &Self)
    }
}

impl LocalTime for TwoHoursAhead {
    fn offset_at(&self, _: i64) -> i32 {
        2 * 60 * 60
    }
}

/// The program on a headless stage.
pub(super) struct Bench {
    pub(super) window: MainWindow,
    pub(super) stage: Stage,
    pub(super) folder: Arc<TestFolder>,
    pub(super) clipboard: MemoryClipboard,
    /// The dialog for files, with the answers that are still to come.
    pub(super) dialog: Arc<AnswerDialog>,
    pub(super) desk: Rc<RefCell<Desk>>,
    /// Announces something as the system does.
    pub(super) news: Sender<SystemNews>,
    /// Hands over what another start of the program was asked for.
    starts: Sender<Handover>,
    /// The marks with which the window was brought to the front.
    pub(super) came_to_front: Rc<RefCell<Vec<Option<StartMark>>>>,
    clock: Rc<Cell<Duration>>,
    /// The time and the day for the program, if it is not the time now.
    date: Rc<Cell<Option<Time>>>,
    /// The texts of the language, if it is not that of the source.
    catalogue: Catalogue,
}

/// What the program finds when it starts.
#[derive(Default)]
pub(super) struct Setup {
    /// The answers of the dialogs for files.
    pub(super) files: Vec<Option<PathBuf>>,
    /// The language of the system. English if there is none.
    pub(super) language: Option<&'static str>,
    pub(super) clipboard: MemoryClipboard,
    /// A folder that is the trash. There is no trash without one.
    pub(super) trash: Option<PathBuf>,
    /// The store of the system for passwords.
    pub(super) secrets: MemorySecrets,
    /// Nobody has confirmed the note before the first use yet. Otherwise this
    /// is done before the test begins.
    pub(super) is_first_start: bool,
    /// What opens an address. Otherwise nothing happens.
    pub(super) open_address: Option<fn(&WebAddress) -> std::io::Result<()>>,
    /// The day on which the program starts. It stays this day until
    /// [`Bench::set_day`]. Otherwise it is the day of the test.
    pub(super) day: Option<&'static str>,
}

/// Noon of a day such as `2027-02-01`.
fn noon(day: &str) -> Time {
    Time::parse_iso(&format!("{day}T12:00:00Z")).expect(day)
}

/// There is a folder for documents if the test has made one.
pub(super) fn paths_in(folder: &Path) -> AppPaths {
    AppPaths {
        config: folder.join("config"),
        data: folder.join("data"),
        documents: Some(folder.join("documents")).filter(|documents| documents.is_dir()),
    }
}

/// Puts values into a text, as the window does: `{}` or `{0}`, `{1}`.
pub(super) fn fill(text: &str, values: &[&str]) -> String {
    let mut text = text.to_owned();
    for (number, value) in values.iter().enumerate() {
        text = text.replacen("{}", value, 1);
        text = text.replace(&format!("{{{number}}}"), value);
    }
    text
}

/// A folder in which nothing can be written until this is dropped.
pub(super) struct Blocked(PathBuf);

impl Blocked {
    fn set_mode(&self, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(mode));
    }
}

impl Drop for Blocked {
    fn drop(&mut self) {
        self.set_mode(0o700);
    }
}

/// Runs something for each of these. A thread has one window, so each of them gets its
/// own. One after the other.
pub(super) fn for_each<T: Send>(ways: impl IntoIterator<Item = T>, act: impl Fn(T) + Sync) {
    let act = &act;
    for way in ways {
        std::thread::scope(|threads| {
            threads.spawn(move || act(way));
        });
    }
}

/// Starts the program once more in the same folder. Slint knows one platform
/// for each thread, so it is another thread.
pub(super) fn start_again(folder: &Arc<TestFolder>, act: impl FnOnce(&Bench) + Send + 'static) {
    start_again_as(folder, false, act);
}

/// The same, where `is_first_start` is that of [`Setup`].
pub(super) fn start_again_as(
    folder: &Arc<TestFolder>,
    is_first_start: bool,
    act: impl FnOnce(&Bench) + Send + 'static,
) {
    let folder = Arc::clone(folder);
    let start = move || {
        let setup = Setup {
            is_first_start,
            ..Setup::default()
        };
        act(&Bench::with(folder, setup));
    };
    if let Err(panic) = std::thread::spawn(start).join() {
        std::panic::resume_unwind(panic);
    }
}

/// A program with an open database in a folder of its own, `shelf`, beside
/// the data folder. `files` are the answers of the dialogs for files.
pub(super) fn open_on_shelf(files: Vec<Option<PathBuf>>) -> (Bench, PathBuf) {
    open_filled_on_shelf(files, |_, _| Ok(()))
}

pub(super) fn open_filled_on_shelf(
    files: Vec<Option<PathBuf>>,
    fill: impl FnOnce(&mut Database, Time) -> keemesh_core::Result<()>,
) -> (Bench, PathBuf) {
    let folder = Arc::new(TestFolder::new());
    let shelf = folder.path().join("shelf");
    std::fs::create_dir(&shelf).unwrap();
    let path = shelf.join("Example.kdbx");
    sample::create(&path, "Example", fill);
    let setup = Setup {
        files,
        ..Setup::default()
    };
    let bench = Bench::with(folder, setup);
    bench.desk.borrow_mut().open_at_start(path.clone());
    bench.settle();
    bench.unlock();
    (bench, path)
}

/// The program with an open database that can only be looked at, because its
/// header is not proven. It was made by hand: a file of version 3.1 with the
/// group "Shops" with the entry "Books", the group "Bank" and the entry "Mail"
/// with an icon without a name.
pub(super) fn open_to_look_at() -> (Bench, PathBuf) {
    let bench = Bench::new();
    let path = bench.folder.path().join("Old.kdbx");
    std::fs::write(&path, include_bytes!("unproven.kdbx")).unwrap();
    bench.desk.borrow_mut().open_at_start(path.clone());
    bench.settle();
    bench.unlock();
    (bench, path)
}

fn open_nothing(_: &WebAddress) -> std::io::Result<()> {
    Ok(())
}

impl Bench {
    /// Starts the program in an empty folder.
    pub(super) fn new() -> Self {
        Self::with(Arc::new(TestFolder::new()), Setup::default())
    }

    /// Starts the program with what an earlier start has left in `folder`.
    pub(super) fn with(folder: Arc<TestFolder>, setup: Setup) -> Self {
        let stage = Stage::new();
        let clipboard = setup.clipboard;
        let is_german = setup.language == Some("de_DE");
        let clock = Rc::new(Cell::new(Duration::from_secs(1_000)));
        let time = Rc::clone(&clock);
        let date = Rc::new(Cell::new(setup.day.map(noon)));
        let day = Rc::clone(&date);
        let (news, events) = channel();
        let dialog = Arc::new(AnswerDialog::new(setup.files));
        let came_to_front = Rc::<RefCell<Vec<_>>>::default();
        let marks = Rc::clone(&came_to_front);
        let system = System {
            paths: paths_in(folder.path()),
            clipboard: Box::new(clipboard.clone()),
            dialog: Arc::clone(&dialog) as _,
            trash: Arc::new(
                setup
                    .trash
                    .map_or_else(FolderTrash::default, FolderTrash::new),
            ),
            secrets: Arc::new(setup.secrets.clone()),
            open_address: setup.open_address.unwrap_or(open_nothing),
            bring_to_front: Box::new(move |_, mark| marks.borrow_mut().push(mark)),
            events: events.into(),
            clock: Box::new(move || Moment::from_start(time.get())),
            date: Box::new(move || day.get().unwrap_or_else(Time::now)),
            local_time: Box::new(TwoHoursAhead),
            language: Some(setup.language.unwrap_or("en_GB").to_owned()),
        };
        let window = MainWindow::new().unwrap();
        let desk = Desk::start(&window, system);
        let (starts, handovers) = channel();
        desk.borrow_mut().listen_to_further_starts(handovers.into());
        stage.resize(window.window(), (1100, 720), 1.0);
        window.show().unwrap();
        let bench = Self {
            window,
            stage,
            folder,
            clipboard,
            dialog,
            desk,
            news,
            starts,
            came_to_front,
            clock,
            date,
            catalogue: if is_german {
                catalogue::catalogue("de")
            } else {
                Catalogue::new()
            },
        };
        bench.settle();
        if !setup.is_first_start && bench.question() == Question::FirstNote {
            bench.press("Understood");
        }
        bench
    }

    /// Creates a database with [`sample::PASSWORD`] in the folder of the
    /// program. It has no central file.
    pub(super) fn create_database(&self, name: &str) -> PathBuf {
        self.press("New database");
        self.type_text(name);
        self.type_password("Master password", sample::PASSWORD);
        self.type_password("Repeat master password", sample::PASSWORD);
        self.scroll_to("Create");
        self.press("Create");
        assert_eq!(self.question(), Question::SetUpCentral);
        self.press("Later");
        assert_eq!(self.page(), Page::Main);
        let paths = paths_in(self.folder.path());
        let folder = paths.documents.unwrap_or(paths.data);
        folder.join(format!("{name}.kdbx"))
    }

    /// Adds an entry to the group that is selected.
    #[track_caller]
    pub(super) fn add_entry(&self, title: &str) {
        self.press("New entry");
        self.type_text(title);
        self.press("Save");
        assert_eq!(self.page(), Page::Main);
    }

    /// Lets every save into a folder fail.
    pub(super) fn block_folder(&self, name: &str) -> Blocked {
        let blocked = Blocked(self.folder.path().join(name));
        blocked.set_mode(0o500);
        blocked
    }

    /// Unlocks the database of the present tab.
    pub(super) fn unlock(&self) {
        self.type_password("Master password", sample::PASSWORD);
        self.press("Unlock");
        assert_eq!(self.page(), Page::Main);
    }

    pub(super) fn page(&self) -> Page {
        self.window.global::<Shell>().get_page()
    }

    pub(super) fn question(&self) -> Question {
        self.window.global::<Questions>().get_open()
    }

    /// Runs a command, as a menu does.
    pub(super) fn run(&self, command: Command) {
        self.window.global::<Commands>().invoke_run(command);
        self.settle();
    }

    /// A text of the window in the language of this bench. Tests name texts
    /// in the language of the source.
    pub(super) fn say(&self, text: &str) -> String {
        catalogue::translated(&self.catalogue, text)
    }

    /// Waits until no job runs any more.
    pub(super) fn settle(&self) {
        let start = std::time::Instant::now();
        loop {
            self.window.invoke_job_ended();
            if !self.desk.borrow().is_busy() {
                break;
            }
            assert!(start.elapsed() < PATIENCE, "a job does not end");
            std::thread::sleep(Duration::from_millis(2));
        }
        self.redraw();
    }

    /// Works on until something has happened that comes from another thread.
    pub(super) fn settle_until(&self, has_happened: impl Fn(&Self) -> bool) {
        let start = std::time::Instant::now();
        loop {
            self.settle();
            if has_happened(self) {
                return;
            }
            assert!(start.elapsed() < PATIENCE, "it does not happen");
        }
    }

    /// Starts the program once more, with these files. Returns whether this one
    /// has taken them over.
    pub(super) fn start_beside(&self, files: &[&Path]) -> bool {
        let request = Request {
            files: files.iter().map(|&file| file.to_owned()).collect(),
            mark: StartMark::new("a mark"),
        };
        let (sender, answers) = channel();
        let answer = move |is_taken| sender.send(is_taken).unwrap();
        self.starts.send(Handover::new(request, answer)).unwrap();
        let answered = Cell::new(None);
        self.settle_until(|_| {
            answered.set(answered.get().or(answers.try_recv().ok()));
            answered.get().is_some()
        });
        self.settle();
        answered.get().unwrap()
    }

    /// Lets the window arrange itself anew.
    pub(super) fn redraw(&self) {
        self.stage.advance(Duration::from_millis(300));
        self.stage.draw();
    }

    /// Lets the time of the program go on, with a tick for each second.
    pub(super) fn wait(&self, seconds: u64) {
        self.pass(seconds);
        self.settle();
    }

    /// The same while a job runs: its result is not taken over yet.
    pub(super) fn pass(&self, seconds: u64) {
        for _ in 0..seconds {
            self.clock.set(self.clock.get() + Duration::from_secs(1));
            self.window.global::<Shell>().invoke_tick();
        }
    }

    /// Lets it be another day for the program.
    pub(super) fn set_day(&self, day: &str) {
        self.date.set(Some(noon(day)));
    }

    /// The elements that are visible and have this name.
    pub(super) fn all(&self, name: &str) -> Vec<ElementHandle> {
        ElementHandle::find_by_accessible_label(&self.window, &self.say(name))
            .filter(|element| element.size().width > 0.0)
            .collect()
    }

    pub(super) fn has(&self, name: &str) -> bool {
        !self.all(name).is_empty()
    }

    fn controls(&self, name: &str, roles: &[AccessibleRole]) -> Vec<ElementHandle> {
        let mut found = self.all(name);
        found.retain(|element| {
            element
                .accessible_role()
                .is_some_and(|role| roles.contains(&role))
        });
        found
    }

    /// The only control with this name.
    #[track_caller]
    fn control(&self, name: &str, roles: &[AccessibleRole]) -> ElementHandle {
        let mut found = self.controls(name, roles);
        assert_eq!(
            found.len(),
            1,
            "controls with the name \"{name}\" as {roles:?}"
        );
        found.remove(0)
    }

    /// Presses a button as a screen reader does.
    #[track_caller]
    pub(super) fn press(&self, name: &str) {
        let button = self.control(name, &[AccessibleRole::Button]);
        assert_ne!(
            button.accessible_enabled(),
            Some(false),
            "\"{name}\" can be pressed"
        );
        button.invoke_accessible_default_action();
        self.settle();
    }

    /// Presses a button and does not wait for what it has begun.
    #[track_caller]
    pub(super) fn start_to_press(&self, name: &str) {
        self.control(name, &[AccessibleRole::Button])
            .invoke_accessible_default_action();
        self.redraw();
    }

    /// Presses a button in the dialog on top. The page below can have one
    /// with the same name.
    #[track_caller]
    pub(super) fn press_on_top(&self, name: &str) {
        let button = self.controls(name, &[AccessibleRole::Button]).pop();
        button
            .expect("a button on top")
            .invoke_accessible_default_action();
        self.settle();
    }

    /// Lets the next dialog for files answer with these files. Each one has a
    /// name and its content.
    pub(super) fn choose_next(&self, files: &[(&str, &[u8])]) {
        let paths = files.iter().map(|(name, content)| {
            let path = self.folder.path().join(name);
            std::fs::write(&path, content).unwrap();
            path
        });
        self.dialog.answer_later(paths.collect());
    }

    pub(super) fn has_text(&self, part: &str) -> bool {
        self.names().iter().any(|name| name.contains(part))
    }

    /// Selects something that is also in a list below the dialog.
    #[track_caller]
    pub(super) fn select_on_top(&self, name: &str) {
        let item = self.controls(name, &[AccessibleRole::ListItem]).pop();
        item.expect("an item on top")
            .invoke_accessible_default_action();
        self.settle();
    }

    #[track_caller]
    pub(super) fn is_enabled(&self, name: &str) -> bool {
        self.control(name, &[AccessibleRole::Button])
            .accessible_enabled()
            != Some(false)
    }

    /// Writes into a text field.
    #[track_caller]
    pub(super) fn enter(&self, name: &str, text: &str) {
        let field = self.control(name, &[AccessibleRole::TextInput]);
        field.set_accessible_value(text);
        self.settle();
    }

    #[track_caller]
    pub(super) fn text_in(&self, name: &str) -> String {
        let field = self.control(name, &[AccessibleRole::TextInput]);
        field
            .accessible_value()
            .map(String::from)
            .unwrap_or_default()
    }

    /// Selects a row of a list or one of several choices. An entry that is in
    /// the tree as well is selected in the list.
    #[track_caller]
    pub(super) fn select(&self, name: &str) {
        if self.rows_in(name, LIST).is_empty() {
            self.act_on(
                name,
                &[AccessibleRole::ListItem, AccessibleRole::RadioButton],
            );
        } else {
            self.row(name, LIST).invoke_accessible_default_action();
            self.settle();
        }
    }

    #[track_caller]
    pub(super) fn select_in_tree(&self, name: &str) {
        self.row(name, TREE).invoke_accessible_default_action();
        self.settle();
    }

    fn rows_in(&self, name: &str, list: &str) -> Vec<ElementHandle> {
        let mut rows = self.all(name);
        rows.retain(|row| row.type_name().is_some_and(|name| name == list));
        rows
    }

    /// The only row with this name in [`LIST`] or [`TREE`].
    #[track_caller]
    pub(super) fn row(&self, name: &str, list: &str) -> ElementHandle {
        let mut rows = self.rows_in(name, list);
        assert_eq!(rows.len(), 1, "\"{name}\" as {list}");
        rows.remove(0)
    }

    /// The names of the rows of the tree or of the list that are drawn.
    pub(super) fn rows(&self, list: &str) -> Vec<String> {
        let rows = ElementHandle::find_by_element_type_name(&self.window, list);
        let names = rows.filter_map(|row| row.accessible_label());
        names.map(String::from).collect()
    }

    /// The name of the row that is marked in the tree or in the list.
    pub(super) fn marked(&self, list: &str) -> Option<String> {
        let rows = ElementHandle::find_by_element_type_name(&self.window, list);
        let mut marked = rows.filter(|row| row.accessible_item_selected() == Some(true));
        let name = marked.next()?.accessible_label().map(String::from);
        assert!(marked.next().is_none(), "only one row is marked");
        name
    }

    /// Opens or closes a group of the tree.
    #[track_caller]
    pub(super) fn toggle(&self, name: &str) {
        self.row(name, TREE).invoke_accessible_expand_action();
        self.settle();
    }

    /// Turns a switch on or off.
    #[track_caller]
    pub(super) fn switch(&self, name: &str) {
        self.act_on(name, &[AccessibleRole::Switch]);
    }

    #[track_caller]
    pub(super) fn select_tab(&self, name: &str) {
        self.act_on(name, &[AccessibleRole::Tab]);
    }

    /// Opens a section of the settings: in the list beside them, or on the page
    /// from which the compact layout gets there.
    #[track_caller]
    pub(super) fn open_section(&self, name: &str) {
        if self.window.global::<Metrics>().get_compact() {
            if self.window.global::<Preferences>().get_has_section() {
                self.go_back();
            }
            if !self.has(name) {
                self.scroll_to(name);
            }
            self.press(name);
        } else {
            self.select_tab(name);
        }
    }

    #[track_caller]
    fn act_on(&self, name: &str, roles: &[AccessibleRole]) {
        self.control(name, roles).invoke_accessible_default_action();
        self.settle();
    }

    /// Lets the mouse rest on the middle of an element.
    pub(super) fn point_at(&self, element: &ElementHandle) {
        let (corner, size) = (element.absolute_position(), element.size());
        let position =
            LogicalPosition::new(corner.x + size.width / 2.0, corner.y + size.height / 2.0);
        let window = self.window.window();
        window.dispatch_event(WindowEvent::PointerMoved { position });
        // Longer than it takes until a small text appears.
        for _ in 0..4 {
            self.stage.advance(Duration::from_millis(500));
            self.redraw();
        }
    }

    /// Clicks into the middle of an element.
    pub(super) fn click_at(&self, element: &ElementHandle, count: usize) {
        let (corner, size) = (element.absolute_position(), element.size());
        let position =
            LogicalPosition::new(corner.x + size.width / 2.0, corner.y + size.height / 2.0);
        let window = self.window.window();
        let button = PointerEventButton::Left;
        window.dispatch_event(WindowEvent::PointerMoved { position });
        for _ in 0..count {
            window.dispatch_event(WindowEvent::PointerPressed { position, button });
            window.dispatch_event(WindowEvent::PointerReleased { position, button });
        }
        window.dispatch_event(WindowEvent::PointerExited);
        self.settle();
    }

    /// Types a password into its field, as a person does.
    #[track_caller]
    pub(super) fn type_password(&self, name: &str, password: &str) {
        let field = self.control(name, &[AccessibleRole::TextInput]);
        self.click_at(&field, 1);
        self.type_text(password);
    }

    /// Presses and releases a key in the control that has the focus.
    pub(super) fn key(&self, key: impl Into<SharedString>) {
        let text = key.into();
        let window = self.window.window();
        window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        window.dispatch_event(WindowEvent::KeyReleased { text });
        self.settle();
    }

    /// Types a text into the control that has the focus.
    pub(super) fn type_text(&self, text: &str) {
        let window = self.window.window();
        for character in text.chars() {
            let text = SharedString::from(character);
            window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
            window.dispatch_event(WindowEvent::KeyReleased { text });
            self.stage.advance(Duration::from_millis(30));
        }
        self.settle();
    }

    /// Presses a key together with Ctrl.
    pub(super) fn control_key(&self, key: char) {
        self.key_with(Key::Control, key);
    }

    /// Presses a key together with another one that is held.
    pub(super) fn key_with(&self, held: Key, key: impl Into<SharedString>) {
        let held: SharedString = held.into();
        let window = self.window.window();
        window.dispatch_event(WindowEvent::KeyPressed { text: held.clone() });
        self.key(key);
        window.dispatch_event(WindowEvent::KeyReleased { text: held });
        self.settle();
    }

    /// The names of everything that is visible, for the message of a test
    /// that fails.
    pub(super) fn names(&self) -> Vec<String> {
        let window = i_slint_backend_testing::ElementRoot::root_element(&self.window);
        let mut names = Vec::new();
        window
            .query_descendants()
            .match_predicate(|_| true)
            .find_all()
            .iter()
            .for_each(|element| {
                if let Some(name) = element.accessible_label().filter(|name| !name.is_empty()) {
                    names.push(format!("{name} ({:?})", element.accessible_role()));
                }
            });
        names
    }
}
