//! Pictures of every page for people to look at, in both languages and both
//! colour schemes. The test is only run on request:
//!
//! ```text
//! KEEMESH_PICTURES=<folder> cargo test -p keemesh-ui pictures -- --ignored
//! ```

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use keemesh_platform::testing::TestFolder;
use slint::{ComponentHandle, Model, SharedString, platform::Key};

use super::{
    bench::{Bench, Setup, fill},
    pictograms, sample,
};
use crate::generated::{
    Browser, Command, DatabaseSettings, EntryEditor, GroupForm, LoadCentral, MainWindow,
    NewDatabase, Page, PathDialog, Preferences, Question, Questions, Shell, StartPage, ThemeChoice,
    Unlock,
};

/// One way through the program with pictures on the way.
pub(super) struct Tour {
    pub(super) bench: Bench,
    out: PathBuf,
    is_german: bool,
    is_dark: bool,
}

impl Tour {
    /// Starts the program with the database of a family that is open already.
    pub(super) fn new(out: &Path, is_german: bool, is_dark: bool, files: &[&str]) -> Self {
        let folder = Arc::new(TestFolder::new());
        let place = |name: &&str| Some(folder.path().join(name));
        let setup = Setup {
            files: files.iter().map(place).collect(),
            language: is_german.then_some("de_DE"),
            ..Setup::default()
        };
        let bench = Bench::with(folder, setup);
        let theme = if is_dark {
            ThemeChoice::Dark
        } else {
            ThemeChoice::Light
        };
        bench.window.global::<Preferences>().invoke_set_theme(theme);
        bench.settle();
        Self {
            bench,
            out: out.to_owned(),
            is_german,
            is_dark,
        }
    }

    pub(super) fn picture(&self, name: &str) {
        let language = if self.is_german { "de" } else { "en" };
        let scheme = if self.is_dark { "dark" } else { "light" };
        let file = format!("{name}-{language}-{scheme}.png");
        // Whatever still moves comes to rest.
        self.bench.redraw();
        self.bench.redraw();
        let folder = self.bench.folder.path().to_string_lossy();
        // The program writes a path below the home folder in this way.
        let home = std::env::var("HOME").unwrap_or_default();
        let short = folder.replacen(&home, "~", 1);
        let documents = self.name("Documents", "Dokumente");
        let places = [
            (format!("{short}/shelf"), format!("~/{documents}")),
            (format!("{short}/data"), "~/.local/share/keemesh".to_owned()),
            (format!("{folder}/shelf"), format!("/home/user/{documents}")),
            (
                format!("{folder}/data"),
                "/home/user/.local/share/keemesh".to_owned(),
            ),
            (format!("{folder}/"), "/home/user/".to_owned()),
        ];
        let turned = |(real, shown): &(String, String)| (shown.clone(), real.clone());
        let back = places.each_ref().map(turned);
        replace_paths(&self.bench.window, &places);
        self.bench.stage.save_picture(&self.out.join(file));
        replace_paths(&self.bench.window, &back);
    }

    /// The calendar beside the expiry date in the editor (UI-50b).
    fn calendar(&self, name: &str) {
        let bench = &self.bench;
        let editor = bench.window.global::<EntryEditor>();
        editor.invoke_set_expires(true);
        bench.settle();
        bench.enter("Expiry date", self.name("2026-12-24", "24.12.2026"));
        bench.click_at(&bench.all("Expiry date")[0], 1);
        self.picture(name);
        bench.key(Key::Escape);
    }

    /// A name from the sample, which has its own words in each language.
    pub(super) fn name(&self, english: &'static str, german: &'static str) -> &'static str {
        if self.is_german { german } else { english }
    }

    pub(super) fn open_family(&self) -> PathBuf {
        let folder = self.bench.folder.path().join("shelf");
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(self.name("Family.kdbx", "Familie.kdbx"));
        sample::family(&path, self.is_german);
        self.bench.desk.borrow_mut().open_at_start(path.clone());
        self.bench.settle();
        path
    }
}

/// Replaces the beginning of every path in the window. A picture must not show
/// where it was made.
fn replace_paths(window: &MainWindow, places: &[(String, String)]) {
    let replaced = |text: SharedString| {
        let mut found = places.iter().filter(|(from, _)| text.contains(from));
        let new = found.next().map(|(from, to)| text.replace(from, to).into());
        new.unwrap_or(text)
    };
    macro_rules! replace {
        ($($global:ident: $($get:ident $set:ident)+;)*) => {$({
            let global = window.global::<$global>();
            $(global.$set(replaced(global.$get()));)+
        })*};
    }
    replace! {
        NewDatabase: get_path set_path get_key_file set_key_file;
        Unlock: get_path set_path get_key_file set_key_file get_rescued_path set_rescued_path;
        Questions: get_path set_path get_link set_link get_rescued set_rescued;
        PathDialog: get_path set_path;
        DatabaseSettings: get_path set_path;
        LoadCentral: get_central set_central get_path set_path;
    }
    let settings = window.global::<DatabaseSettings>();
    let mut sync = settings.get_sync();
    sync.path = replaced(sync.path);
    settings.set_sync(sync);
    let databases = window.global::<StartPage>().get_databases();
    for (index, mut row) in databases.iter().enumerate() {
        row.folder = replaced(row.folder);
        databases.set_row_data(index, row);
    }
    let notices = window.global::<Shell>().get_notices();
    for (index, mut notice) in notices.iter().enumerate() {
        (notice.first, notice.second) = (replaced(notice.first), replaced(notice.second));
        notices.set_row_data(index, notice);
    }
}

/// From the empty start page to a database with one entry.
fn beginning(out: &Path, is_german: bool, is_dark: bool) {
    let tour = Tour::new(out, is_german, is_dark, &[]);
    let bench = &tour.bench;
    tour.picture("01-start-empty");
    bench.press("New database");
    tour.picture("02-new-database");
    bench.type_text(tour.name("Family", "Familie"));
    bench.type_password("Master password", sample::PASSWORD);
    bench.type_password("Repeat master password", "another");
    bench.press("Create");
    assert_eq!(bench.page(), Page::NewDatabase);
    tour.picture("03-new-database-mistake");
    bench.press("Choose…");
    tour.picture("04-path-of-a-file");
    bench.press_on_top("Cancel");
    bench.press("Cancel");
    bench.create_database(tour.name("Travel", "Reise"));
    tour.picture("05-main-empty");
}

/// Browsing, searching, details, menus and dialogs of a filled database.
fn browsing(out: &Path, is_german: bool, is_dark: bool) {
    let tour = Tour::new(out, is_german, is_dark, &[]);
    let bench = &tour.bench;
    tour.open_family();
    tour.picture("10-unlock");
    bench.type_password("Master password", "a wrong password");
    bench.press("Unlock");
    tour.picture("11-unlock-wrong");
    bench.unlock();
    bench.select(tour.name("Money", "Geld"));
    bench.select(tour.name("Example Bank", "Beispielbank"));
    tour.picture("12-main");
    let password = fill(&bench.say("Show {}"), &[&bench.say("Password")]);
    bench.press(&password);
    bench.press(&fill(&bench.say("Copy {}"), &[&bench.say("Password")]));
    tour.picture("13-main-password-shown");
    bench.stage.resize(bench.window.window(), (760, 480), 1.0);
    tour.picture("14-main-small");
    bench.stage.resize(bench.window.window(), (1100, 720), 1.0);
    bench.select(tour.name("Credit card", "Kreditkarte"));
    tour.picture("15-main-expired-entry");
    bench.press("Menu");
    tour.picture("16-main-menu");
    bench.press("New group");
    tour.picture("17-group-new");
    bench.window.global::<GroupForm>().invoke_set_expires(true);
    bench.settle();
    bench.enter("Expiry date", tour.name("2027-03-31", "31.03.2027"));
    bench.click_at(&bench.all("Expiry date")[0], 1);
    tour.picture("26-group-calendar");
    bench.key(Key::Escape);
    bench.press("Cancel");
    bench.press_on_top("Discard");
    bench.enter("Search", "example");
    tour.picture("18-search");
    bench.enter("Search", tour.name("nothing like it", "gibt es nicht"));
    tour.picture("19-search-nothing");
    bench.enter("Search", "");
    bench.press("Expired");
    tour.picture("20-expired");
    bench.press("Attachments");
    tour.picture("28-with-attachments");
    bench.select(tour.name("Shopping", "Einkaufen"));
    bench.select(tour.name("Book shop", "Buchladen"));
    bench.run(Command::MoveEntry);
    tour.picture("21-move-to");
    bench.press("Cancel");
    bench.select(tour.name("Recycle bin", "Papierkorb"));
    bench.select(tour.name("Old forum", "Altes Forum"));
    bench.run(Command::DeleteEntry);
    assert_eq!(bench.question(), Question::DeleteEntryForGood);
    tour.picture("22-delete-for-good");
    bench.press("Back");
    bench.run(Command::EmptyRecycleBin);
    tour.picture("23-empty-recycle-bin");
    bench.press("Back");
    bench.run(Command::About);
    tour.picture("24-about");
    bench.press_on_top("Close");
    bench.run(Command::Preferences);
    tour.picture("25-settings");
    bench.select_tab("Security");
    tour.picture("27-settings-security");
    bench.press("Done");
}

/// The editor with all its sections, and the history.
fn editing(out: &Path, is_german: bool, is_dark: bool) {
    let tour = Tour::new(out, is_german, is_dark, &[]);
    let bench = &tour.bench;
    tour.open_family();
    bench.unlock();
    bench.select(tour.name("Money", "Geld"));
    bench.select(tour.name("Example Bank", "Beispielbank"));
    bench.press(&fill(&bench.say("History ({})"), &["2"]));
    tour.picture("30-history");
    bench.press("Back");
    bench.press("Edit");
    tour.picture("31-editor");
    tour.calendar("39-calendar");
    let editor = bench.window.global::<EntryEditor>();
    editor.invoke_set_expires(false);
    bench.settle();
    bench.press("Generate password");
    tour.picture("32-generator");
    bench.press("Use password");
    bench.select_tab("Fields and files");
    bench.press("Add field");
    let value = fill(&bench.say("Value of {}"), &[&bench.say("New field")]);
    bench.enter(&value, "1");
    bench.press("Save");
    tour.picture("33-editor-fields");
    bench.select_tab("One-time code");
    tour.picture("34-editor-code");
    bench.select_tab("Icon");
    tour.picture("35-editor-icon");
    bench.select_tab("History");
    tour.picture("36-editor-history-blocked");
    bench.press("Cancel");
    assert_eq!(bench.question(), Question::LeaveEditor);
    tour.picture("37-leave-editor");
    bench.press("Discard");
    bench.stage.resize(bench.window.window(), (760, 480), 1.0);
    bench.press("Edit");
    tour.picture("38-editor-small");
    bench.key(Key::Escape);
}

/// The icons of the database: in the editor, in the dialog of a group and in the
/// settings.
fn icons(out: &Path, is_german: bool, is_dark: bool) {
    let tour = Tour::new(out, is_german, is_dark, &[]);
    let bench = &tour.bench;
    // Without a database there is only a hint.
    bench.run(Command::Preferences);
    bench.select_tab("Icons");
    tour.picture("70-icons-nothing-open");
    bench.press("Done");
    tour.open_family();
    bench.unlock();
    bench.select(tour.name("Money", "Geld"));
    bench.select(tour.name("Tax office", "Finanzamt"));
    bench.press("Edit");
    bench.select_tab("Icon");
    tour.picture("71-icon-choice");
    let new = tour.name("Tax portal.png", "Steuerportal.png");
    bench.choose_next(&[
        (new, &pictograms::HEART.file()),
        (
            tour.name("rails.png", "Schienen.png"),
            &pictograms::RAILS.file(),
        ),
        (tour.name("notes.txt", "Notizen.txt"), b"no picture"),
        (new, &pictograms::HEART.file()),
    ]);
    bench.press("Add picture…");
    tour.picture("72-icon-added");
    bench.enter("Search icons", tour.name("ga", "gä"));
    tour.picture("73-icon-search");
    bench.enter(
        "Search icons",
        tour.name("nothing like it", "gibt es nicht"),
    );
    tour.picture("74-icon-search-nothing");
    bench.press("Cancel");
    bench.press_on_top("Discard");
    bench.select(tour.name("Example Bank", "Beispielbank"));
    bench.press("Edit");
    bench.select_tab("Icon");
    bench.press("Remove icon");
    tour.picture("75-icon-remove");
    bench.press("Back");
    bench.press("Cancel");
    bench.run(Command::EditGroup);
    tour.picture("76-group-edit");
    bench.stage.resize(bench.window.window(), (760, 480), 1.0);
    tour.picture("85-group-small");
    bench.choose_next(&[
        (new, &pictograms::HEART.file()),
        (
            tour.name("rails.png", "Schienen.png"),
            &pictograms::RAILS.file(),
        ),
        (tour.name("notes.txt", "Notizen.txt"), b"no picture"),
        ("bank.png", &pictograms::COLUMNS.file()),
        ("book.png", &pictograms::BOOK.file()),
        ("leaf.png", &pictograms::LEAF.file()),
    ]);
    bench.press("Add picture…");
    tour.picture("84-group-small");
    bench.stage.resize(bench.window.window(), (1100, 720), 1.0);
    bench.press_on_top("Cancel");
    bench.press_on_top("Discard");

    bench.run(Command::Preferences);
    bench.select_tab("Icons");
    tour.picture("77-icons");
    bench.select(tour.name("Railway", "Eisenbahn"));
    bench.press("Rename…");
    tour.picture("78-icon-name");
    bench.press_on_top("Cancel");
    bench.control_key('a');
    tour.picture("79-icons-selected");
    bench.key(Key::Delete);
    tour.picture("80-icons-remove");
    bench.press("Back");
    bench.press(&fill(&bench.say("Remove {} unused…"), &["6"]));
    tour.picture("81-icons-remove-unused");
    bench.press("Back");
    bench.stage.resize(bench.window.window(), (760, 480), 1.0);
    tour.picture("82-icons-small");
    bench.stage.resize(bench.window.window(), (1100, 720), 1.0);
    bench.press("Done");
    bench.run(Command::StartPage);
    bench.create_database(tour.name("Travel", "Reise"));
    bench.run(Command::Preferences);
    bench.select_tab("Icons");
    tour.picture("83-icons-none-yet");
}

/// The smallest window with the widest tree: nothing of the editor and of the
/// history may be cut off (UI-12).
fn narrow(out: &Path, is_german: bool, is_dark: bool) {
    let tour = Tour::new(out, is_german, is_dark, &[]);
    let bench = &tour.bench;
    tour.open_family();
    bench.unlock();
    bench.stage.resize(bench.window.window(), (760, 480), 1.0);
    let browser = bench.window.global::<Browser>();
    browser.set_tree_width(339.0);
    bench.redraw();
    bench.select(tour.name("Money", "Geld"));
    bench.select(tour.name("Credit card", "Kreditkarte"));
    bench.press("Edit");
    bench.window.global::<EntryEditor>().invoke_expire_in(12);
    bench.settle();
    tour.picture("60-narrow-editor");
    bench.stage.resize(bench.window.window(), (760, 700), 1.0);
    bench.redraw();
    tour.calendar("66-narrow-calendar");
    bench.stage.resize(bench.window.window(), (760, 480), 1.0);
    bench.redraw();
    bench.press("Cancel");
    bench.press("Discard");
    bench.select(tour.name("Example Bank", "Beispielbank"));
    bench.press("Edit");
    for (section, name) in [
        ("Fields and files", "61-narrow-fields"),
        ("One-time code", "62-narrow-code"),
        ("Icon", "63-narrow-icon"),
        ("History", "64-narrow-editor-history"),
    ] {
        bench.select_tab(section);
        tour.picture(name);
    }
    bench.press("Cancel");
    bench.press(&fill(&bench.say("History ({})"), &["2"]));
    tour.picture("65-narrow-history");
}

/// What happens if something goes wrong.
fn trouble(out: &Path, is_german: bool, is_dark: bool) {
    let tour = Tour::new(out, is_german, is_dark, &[]);
    let bench = &tour.bench;
    let path = tour.open_family();
    bench.unlock();
    let shelf = bench.block_folder("shelf");
    bench.select(tour.name("Money", "Geld"));
    bench.run(Command::NewEntry);
    bench.enter("Title", tour.name("Library card", "Büchereiausweis"));
    bench.press("Save");
    tour.picture("40-not-saved");
    bench.run(Command::Lock);
    tour.picture("41-hidden");
    bench.press("Discard changes…");
    tour.picture("42-discard-for-good");
    bench.press("Back");
    // Nobody is there any more: the changes go into the data folder.
    bench.wait(10 * 60);
    assert_eq!(bench.page(), Page::Unlock);
    tour.picture("43-unlock-rescued");
    drop(shelf);
    bench.unlock();
    tour.picture("44-main-rescued");
    // Another program has written the file.
    sample::create_other(&path);
    bench.select(tour.name("Money", "Geld"));
    bench.run(Command::NewGroup);
    bench.type_text(tour.name("Insurance", "Versicherung"));
    bench.press("Create");
    tour.picture("45-saved-beside");
    // Without automatic saving, and with a second database.
    bench
        .window
        .global::<Preferences>()
        .invoke_set_save_automatically(false);
    bench.settle();
    bench.run(Command::DeleteGroup);
    bench.run(Command::StartPage);
    tour.picture("46-start-with-list");
    bench.create_database(tour.name("Travel", "Reise"));
    tour.picture("47-two-databases");
    assert!(!bench.window.invoke_close_asked());
    assert_eq!(bench.question(), Question::UnsavedQuit);
    tour.picture("48-unsaved-quit");
    bench.key(Key::Escape);
    bench.select_in_tree(tour.name("Money", "Geld"));
    bench.run(Command::NewGroup);
    bench.type_text(tour.name("Savings", "Sparen"));
    bench.press("Create");
    bench.run(Command::Lock);
    assert_eq!(bench.question(), Question::UnsavedLock);
    tour.picture("49-unsaved-lock");
}

#[test]
#[ignore = "makes pictures for people to look at"]
fn pictures() {
    take(&[beginning, browsing, editing, icons, narrow, trouble]);
}

/// Goes every way in both languages and both colour schemes, and leaves the
/// pictures in the folder that the environment names.
pub(super) fn take(tours: &[fn(&Path, bool, bool)]) {
    let out = PathBuf::from(std::env::var_os("KEEMESH_PICTURES").expect("a folder"));
    std::fs::create_dir_all(&out).unwrap();
    std::thread::scope(|threads| {
        for tour in tours {
            for (is_german, is_dark) in [(false, false), (false, true), (true, false), (true, true)]
            {
                let out = &out;
                threads.spawn(move || tour(out, is_german, is_dark));
            }
        }
    });
}
