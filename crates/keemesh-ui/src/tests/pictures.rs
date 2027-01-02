//! Pictures of every page for people to look at, in both languages and both
//! colour schemes. The test is only run on request:
//!
//! ```text
//! KEEMESH_PICTURES=<folder> cargo test -p keemesh-ui pictures -- --ignored
//! ```
//!
//! `KEEMESH_TEXT_SIZE` makes the texts larger, for example `4`, and
//! `KEEMESH_COLOUR_SCHEME` names another colour scheme by its key. The same ways
//! are gone in every run of the tests to check that everything fits.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use keemesh_platform::testing::TestFolder;
use slint::{ComponentHandle, Model, SharedString, platform::Key};

use super::{
    bench::{Bench, Setup, fill},
    fingers::{PHONE, SMALLEST},
    fitting, pictograms, sample,
};
use crate::generated::{
    Browser, Command, DatabaseSettings, DateOwner, DatePicker, EntryEditor, GroupForm, LoadCentral,
    MainWindow, NewDatabase, Page, PathDialog, Preferences, Question, Questions, Schemes, Shell,
    StartPage, ThemeChoice, Unlock,
};

/// The sections of the settings that show the same whatever is open, after the
/// first of them.
pub(super) const SECTIONS: [(&str, &str); 3] = [
    ("Saving", "25b-settings-saving"),
    ("Security", "27-settings-security"),
    ("About KeeMesh", "27a-settings-about"),
];

/// How the program looks on a way through it.
pub(super) struct Look<'a> {
    is_german: bool,
    is_dark: bool,
    /// The pixels that every text gets in addition (UI-05a).
    text_size: i32,
    purpose: Purpose<'a>,
}

/// What becomes of the pages on the way.
enum Purpose<'a> {
    /// A picture of each one, in this folder.
    Show(&'a Path),
    /// What does not fit on them comes into this list.
    Check(&'a Mutex<Vec<String>>),
}

/// A way through the program.
pub(super) type Way = fn(&Look);

/// One way through the program with pictures on the way.
pub(super) struct Tour<'a> {
    pub(super) bench: Bench,
    look: &'a Look<'a>,
}

impl<'a> Tour<'a> {
    /// Starts the program with the database of a family that is open already.
    pub(super) fn new(look: &'a Look<'a>, files: &[&str]) -> Self {
        let folder = Arc::new(TestFolder::new());
        let place = |name: &&str| Some(folder.path().join(name));
        let setup = Setup {
            files: files.iter().map(place).collect(),
            language: look.is_german.then_some("de_DE"),
            ..Setup::default()
        };
        let bench = Bench::with(folder, setup);
        let theme = if look.is_dark {
            ThemeChoice::Dark
        } else {
            ThemeChoice::Light
        };
        bench.window.global::<Preferences>().invoke_set_theme(theme);
        if let (Purpose::Show(_), Ok(key)) = (&look.purpose, std::env::var("KEEMESH_COLOUR_SCHEME"))
        {
            let schemes = bench.window.global::<Schemes>().get_all();
            let place = schemes.iter().position(|scheme| scheme.key == key);
            let place = i32::try_from(place.expect("the key of a scheme")).unwrap();
            let preferences = bench.window.global::<Preferences>();
            preferences.invoke_set_colour_scheme(place);
        }
        bench.enlarge(look.text_size);
        Self { bench, look }
    }

    pub(super) fn picture(&self, name: &str) {
        self.look_at(name, true);
    }

    /// The same where a menu or a calendar is open. It closes when the layout
    /// changes, so the page is looked at in this layout only.
    pub(super) fn picture_of_menu(&self, name: &str) {
        self.look_at(name, false);
    }

    fn look_at(&self, name: &str, in_both_layouts: bool) {
        let language = if self.look.is_german { "de" } else { "en" };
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
        match self.look.purpose {
            Purpose::Show(out) => {
                let scheme = if self.look.is_dark { "dark" } else { "light" };
                let file = format!("{name}-{language}-{scheme}.png");
                self.bench.stage.save_picture(&out.join(file));
            }
            Purpose::Check(list) => {
                let size = self.look.text_size;
                self.at_the_limits(in_both_layouts, |width| {
                    let found = fitting::what_does_not_fit(&self.bench).into_iter();
                    let found = found.map(|what| {
                        format!("{name}, {language}, {size:+} px, {width} wide: {what}")
                    });
                    list.lock().unwrap().extend(found);
                });
            }
        }
        replace_paths(&self.bench.window, &back);
    }

    /// Looks at the page as it is, and in the narrowest window of this layout
    /// or of both.
    fn at_the_limits(&self, in_both_layouts: bool, look: impl Fn(u32)) {
        let bench = &self.bench;
        let size = bench.window.window().size();
        look(size.width);
        let border = bench.narrowest_wide().0;
        let is_seen = |width: &u32| {
            *width < size.width && (in_both_layouts || (*width < border) == (size.width < border))
        };
        for width in [border, PHONE.0, SMALLEST.0].into_iter().filter(is_seen) {
            bench.resize((width, size.height));
            look(width);
        }
        bench.resize((size.width, size.height));
    }

    /// The calendar beside the expiry date in the editor (UI-50b).
    fn calendar(&self, name: &str) {
        let bench = &self.bench;
        let editor = bench.window.global::<EntryEditor>();
        editor.invoke_set_expires(true);
        bench.settle();
        self.open_calendar(self.name("2026-12-24", "24.12.2026"));
        self.picture_of_menu(name);
        bench.key(Key::Escape);
    }

    fn open_calendar(&self, date: &str) {
        let bench = &self.bench;
        bench.scroll_to("Expiry date");
        bench.enter("Expiry date", date);
        bench.click_at(&bench.all("Expiry date")[0], 1);
        let owner = bench.window.global::<DatePicker>().get_owner();
        assert_ne!(owner, DateOwner::None);
    }

    /// A name from the sample, which has its own words in each language.
    pub(super) fn name(&self, english: &'static str, german: &'static str) -> &'static str {
        if self.look.is_german { german } else { english }
    }

    pub(super) fn open_family(&self) -> PathBuf {
        let folder = self.bench.folder.path().join("shelf");
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(self.name("Family.kdbx", "Familie.kdbx"));
        sample::family(&path, self.look.is_german);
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
        (row.folder, row.path) = (replaced(row.folder), replaced(row.path));
        databases.set_row_data(index, row);
    }
    let notices = window.global::<Shell>().get_notices();
    for (index, mut notice) in notices.iter().enumerate() {
        (notice.first, notice.second) = (replaced(notice.first), replaced(notice.second));
        notices.set_row_data(index, notice);
    }
}

/// From the empty start page to a database with one entry.
fn beginning(look: &Look) {
    let tour = Tour::new(look, &[]);
    let bench = &tour.bench;
    // The bench has confirmed it already.
    let questions = bench.window.global::<Questions>();
    questions.set_open(Question::FirstNote);
    tour.picture("00-first-note");
    questions.set_open(Question::None);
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
    bench.scroll_to("Cancel");
    bench.press("Cancel");
    bench.create_database(tour.name("Travel", "Reise"));
    tour.picture("05-main-empty");
}

/// Browsing, searching, details, menus and dialogs of a filled database.
fn browsing(look: &Look) {
    let tour = Tour::new(look, &[]);
    let bench = &tour.bench;
    tour.open_family();
    tour.picture("10-unlock");
    bench.type_password("Master password", "a wrong password");
    bench.press("Unlock");
    tour.picture("11-unlock-wrong");
    bench.unlock();
    // The most rows in the list that a group of the sample has.
    bench.select(tour.name("Home", "Zuhause"));
    tour.picture("16-main-group");
    bench.select(tour.name("Heating", "Heizung"));
    tour.picture("29-main-rows");
    bench.select(tour.name("Money", "Geld"));
    bench.select(tour.name("Example Bank", "Beispielbank"));
    tour.picture("12-main");
    let password = fill(&bench.say("Show {}"), &[&bench.say("Password")]);
    bench.press(&password);
    bench.press(&fill(&bench.say("Copy {}"), &[&bench.say("Password")]));
    tour.picture("13-main-password-shown");
    bench.narrow_desk(480);
    tour.picture("14-main-small");
    bench.stage.resize(bench.window.window(), (1100, 720), 1.0);
    bench.select(tour.name("Credit card", "Kreditkarte"));
    tour.picture("15-main-expired-entry");
    bench.press("Menu");
    tour.picture_of_menu("16-main-menu");
    bench.press("New group");
    tour.picture("17-group-new");
    bench.window.global::<GroupForm>().invoke_set_expires(true);
    bench.settle();
    tour.open_calendar(tour.name("2027-03-31", "31.03.2027"));
    tour.picture_of_menu("26-group-calendar");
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
    let bin = tour.name("Recycle bin", "Papierkorb");
    bench.scroll_tree_to(bin);
    bench.select(bin);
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
    bench.press("Support KeeMesh");
    tour.picture("24a-support");
    bench.press("Maybe later");
    bench.run(Command::Preferences);
    tour.picture("25-settings");
    bench.scroll_to("Sort the tree by title");
    tour.picture("25a-settings-tree");
    for (name, picture) in SECTIONS {
        bench.open_section(name);
        tour.picture(picture);
    }
    bench.press("Done");
}

/// The editor with all its sections, and the history.
fn editing(look: &Look) {
    let tour = Tour::new(look, &[]);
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
    bench.narrow_desk(480);
    bench.press("Edit");
    tour.picture("38-editor-small");
    bench.key(Key::Escape);
}

/// The icons of the database: in the editor, in the dialog of a group and in the
/// settings.
fn icons(look: &Look) {
    let tour = Tour::new(look, &[]);
    let bench = &tour.bench;
    // Without a database there is only a hint.
    bench.run(Command::Preferences);
    bench.open_section("Icons");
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
    bench.narrow_desk(480);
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
    bench.open_section("Icons");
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
    bench.narrow_desk(480);
    tour.picture("82-icons-small");
    bench.stage.resize(bench.window.window(), (1100, 720), 1.0);
    bench.press("Done");
    bench.run(Command::StartPage);
    bench.create_database(tour.name("Travel", "Reise"));
    bench.run(Command::Preferences);
    bench.open_section("Icons");
    tour.picture("83-icons-none-yet");
}

/// The smallest window with the widest tree: nothing of the editor and of the
/// history may be cut off (UI-12).
fn narrow(look: &Look) {
    let tour = Tour::new(look, &[]);
    let bench = &tour.bench;
    tour.open_family();
    bench.unlock();
    bench.narrow_desk(480);
    let browser = bench.window.global::<Browser>();
    browser.set_tree_width(339.0);
    bench.redraw();
    bench.select(tour.name("Money", "Geld"));
    let card = tour.name("Credit card", "Kreditkarte");
    bench.scroll_to(card);
    bench.select(card);
    bench.press("Edit");
    bench.window.global::<EntryEditor>().invoke_expire_in(12);
    bench.settle();
    tour.picture("60-narrow-editor");
    bench.narrow_desk(700);
    bench.redraw();
    tour.calendar("66-narrow-calendar");
    bench.narrow_desk(480);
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
fn trouble(look: &Look) {
    let tour = Tour::new(look, &[]);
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
pub(super) fn take(tours: &[Way]) {
    let out = PathBuf::from(std::env::var_os("KEEMESH_PICTURES").expect("a folder"));
    let text_size = std::env::var("KEEMESH_TEXT_SIZE").map_or(0, |size| size.parse().unwrap());
    std::fs::create_dir_all(&out).unwrap();
    std::thread::scope(|threads| {
        for tour in tours {
            for (is_german, is_dark) in [(false, false), (false, true), (true, false), (true, true)]
            {
                let look = Look {
                    is_german,
                    is_dark,
                    text_size,
                    purpose: Purpose::Show(&out),
                };
                threads.spawn(move || tour(&look));
            }
        }
    });
}

/// Goes every way in both languages with texts of these sizes. On every page
/// where [`take`] makes a picture, everything has to fit.
#[track_caller]
pub(super) fn check(tours: &[Way], text_sizes: &[i32]) {
    let list = Mutex::default();
    std::thread::scope(|threads| {
        for tour in tours {
            for &text_size in text_sizes {
                for is_german in [false, true] {
                    let look = Look {
                        is_german,
                        is_dark: false,
                        text_size,
                        purpose: Purpose::Check(&list),
                    };
                    threads.spawn(move || tour(&look));
                }
            }
        }
    });
    let mut list = list.into_inner().unwrap();
    list.sort_unstable();
    assert!(list.is_empty(), "{}", list.join("\n"));
}

#[test]
fn everything_fits_with_small_and_large_texts() {
    check(
        &[beginning, browsing, editing, icons, narrow, trouble],
        &[0, 6],
    );
}
