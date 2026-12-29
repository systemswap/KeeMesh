//! The way through the folders of a server to the central file (9.4, step 5;
//! NET-01, DB-11).

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use slint::{Model, platform::Key};

use super::{
    bench::Bench,
    central::state,
    fingers::{PHONE, middle},
    sample,
    server_setup::{Home, open_fields, page, problem, step},
    webdav::{
        disk::Disk,
        door::{LOGIN, USER},
    },
};
use crate::generated::{Command, SetupStep};

/// The rows of the list.
const ROWS: &str = "ItemRow";

const CREATE: &str = "Create it here";
const USE: &str = "Use this file";
const NAME: &str = "Name of the new central KDBX";
const PATH: &str = "Path of the central KDBX on the server";
const TYPE: &str = "Enter the path directly";

impl Home {
    /// The setup of the open database, up to the page with the folders.
    fn show_folders(&self, bench: &Bench, button: &str) {
        open_fields(bench, button);
        self.fill(bench, LOGIN);
        bench.press("Connect");
        bench.press("Use this certificate");
        assert_eq!(step(bench), Some(SetupStep::Folders));
    }

    fn disk(&self) -> MutexGuard<'_, Disk> {
        self.dav.disk.lock().unwrap()
    }

    fn add_folders(&self, paths: &[&str]) {
        let paths = paths.iter().map(|path| format!("{path}/"));
        self.disk().folders.extend(paths);
    }

    /// The server does not answer until this is dropped.
    fn hold<'a>(&self, gate: &'a Arc<Mutex<()>>) -> MutexGuard<'a, ()> {
        let of_server = Arc::clone(gate);
        let closed = gate.lock().unwrap();
        self.dav.door().watch = Box::new(move |_| {
            drop(of_server.lock().unwrap_or_else(PoisonError::into_inner));
        });
        closed
    }
}

/// A home with some folders on its server, and a database that has no central file.
fn begin(button: &str) -> (Home, Bench) {
    let home = Home::new();
    home.add_folders(&["Zoo", "Family", "Family/Old", "Family/Old/Older", "Empty"]);
    let bench = home.start();
    let file = bench.create_database("Example");
    bench.add_entry("Mail");
    {
        let mut disk = home.disk();
        disk.put("Family/Shared.kdbx", &std::fs::read(file).unwrap());
        disk.put("Family/notes.txt", b"nothing for us");
    }
    home.show_folders(&bench, button);
    (home, bench)
}

fn way(bench: &Bench) -> Vec<String> {
    page(bench).get_way().iter().map(String::from).collect()
}

fn is_synced(bench: &Bench) {
    assert_eq!((step(bench), &*state(bench)), (None, "synced"));
}

#[test]
fn a_new_file_in_a_folder_that_was_clicked() {
    let (home, bench) = begin("Choose place…");
    // Only what is of use, the folders first.
    assert_eq!(bench.rows(ROWS), ["Empty", "Family", "Zoo"]);
    assert!(!bench.is_enabled("One level up"));
    // The name is that of the local file.
    assert_eq!(bench.text_in(NAME), "Example.kdbx");
    bench.select_on_top("Family");
    assert_eq!(bench.rows(ROWS), ["Old", "Shared.kdbx"]);
    assert_eq!(way(&bench), ["Family"]);
    bench.select_on_top("Old");
    assert_eq!(way(&bench), ["Family", "Old"]);
    // Back over the way and over the button.
    bench.press("Family");
    assert_eq!(way(&bench), ["Family"]);
    bench.press("One level up");
    assert_eq!(way(&bench), [""; 0]);
    bench.select_on_top("Family");
    assert_eq!(bench.text_in(NAME), "Example.kdbx");
    bench.press(CREATE);
    is_synced(&bench);
    let names = ["Family/Example.kdbx", "Family/Shared.kdbx"];
    assert!(names.iter().all(|name| home.disk().get(name).is_some()));
    // Nothing of the server stays in the window.
    assert_eq!(way(&bench), [""; 0]);
    assert_eq!(page(&bench).get_items().row_count(), 0);
    assert_eq!(page(&bench).get_name(), "");
}

/// DB-11, NET-01: the file is taken as it is, and the usual questions follow.
#[test]
fn a_file_that_is_there_is_used_and_never_replaced() {
    let (home, bench) = begin("Choose place…");
    let present = {
        let other = bench.folder.path().join("Other.kdbx");
        sample::create_other(&other);
        std::fs::read(other).unwrap()
    };
    home.disk().put("Family/Other.kdbx", &present);
    bench.select_on_top("Family");
    bench.enter(NAME, "other");
    assert!(bench.has(CREATE) && !bench.has(USE), "that is another name");
    bench.enter(NAME, "Other");
    assert!(bench.has_text("This file is there already."));
    assert_eq!(bench.marked(ROWS).as_deref(), Some("Other.kdbx"));
    // A click takes the name of the file.
    bench.enter(NAME, "New");
    assert_eq!(bench.marked(ROWS), None);
    assert!(bench.has(CREATE) && !bench.has_text("This file is there already."));
    bench.select_on_top("Other.kdbx");
    assert_eq!(bench.text_in(NAME), "Other.kdbx");
    bench.press(USE);
    assert_eq!(
        (step(&bench), &*state(&bench)),
        (None, "target-other-database")
    );
    assert_eq!(home.disk().get("Family/Other.kdbx"), Some(&*present));
}

#[test]
fn a_file_that_has_appeared_meanwhile_is_not_replaced() {
    let (home, bench) = begin("Choose place…");
    let present = home.disk().get("Family/Shared.kdbx").unwrap().to_vec();
    home.disk().put("Example.kdbx", &present);
    bench.press(CREATE);
    assert_eq!(step(&bench), Some(SetupStep::Folders));
    assert_eq!(problem(&bench), ["name", "setup-exists"]);
    assert_eq!(home.disk().get("Example.kdbx"), Some(&*present));
    // Another name creates another file; with this one the file is taken.
    bench.enter(NAME, "Another");
    assert!(bench.has(CREATE) && problem(&bench)[1].is_empty());
    bench.enter(NAME, "Example");
    bench.press(CREATE);
    bench.press(USE);
    is_synced(&bench);
}

#[test]
fn a_name_that_is_not_possible_everywhere_is_refused() {
    let (home, bench) = begin("Choose place…");
    for (name, code) in [
        ("a/b", "file-name-characters"),
        ("Family?", "file-name-characters"),
        (" Family", "file-name-space-at-start"),
        ("con", "file-name-reserved"),
    ] {
        bench.enter(NAME, name);
        bench.press(CREATE);
        assert_eq!(problem(&bench), ["name", code], "{name}");
        assert_eq!(step(&bench), Some(SetupStep::Folders));
    }
    bench.enter(NAME, "");
    assert!(!bench.is_enabled(CREATE));
    assert_eq!(
        home.disk().names(),
        ["Family/Shared.kdbx", "Family/notes.txt"]
    );
}

#[test]
fn a_file_is_chosen_with_the_keyboard_alone() {
    let (home, bench) = begin("Choose file…");
    assert!(!bench.has(NAME) && !bench.is_enabled(USE));
    // The first key leads to the first row.
    bench.key(Key::DownArrow);
    assert_eq!(bench.marked(ROWS).as_deref(), Some("Empty"));
    assert!(!bench.is_enabled(USE), "it is a folder");
    bench.key(Key::DownArrow);
    bench.key(Key::Return);
    assert_eq!(way(&bench), ["Family"]);
    bench.key(Key::Return);
    assert_eq!(way(&bench), ["Family"], "nothing is marked");
    bench.key(Key::Home);
    bench.key(Key::Return);
    bench.key(Key::End);
    bench.key(Key::Return);
    assert_eq!(way(&bench), ["Family", "Old", "Older"]);
    // One level up, the folder is marked that the user comes from.
    for (marked, rest) in [("Older", 2), ("Old", 1)] {
        bench.key(Key::Backspace);
        assert_eq!(bench.marked(ROWS).as_deref(), Some(marked));
        assert_eq!(way(&bench).len(), rest);
    }
    bench.key(Key::DownArrow);
    assert_eq!(bench.marked(ROWS).as_deref(), Some("Shared.kdbx"));
    assert!(bench.is_enabled(USE));
    bench.key(Key::PageUp);
    bench.key(Key::PageDown);
    bench.key(Key::Return);
    is_synced(&bench);
    assert_eq!(
        home.disk().names(),
        ["Family/Shared.kdbx", "Family/notes.txt"]
    );
}

#[test]
fn at_the_top_there_is_no_level_above() {
    let (home, bench) = begin("Choose file…");
    home.dav.logins();
    bench.key(Key::Backspace);
    assert_eq!((way(&bench).len(), home.dav.logins()), (0, 0));
}

/// Whoever goes through the list with the keyboard keeps the name of the new file.
#[test]
fn a_new_file_with_the_keyboard_alone() {
    let (home, bench) = begin("Choose place…");
    bench.key(Key::DownArrow);
    bench.key(Key::DownArrow);
    bench.key(Key::Return);
    bench.key(Key::End);
    assert_eq!(bench.marked(ROWS).as_deref(), Some("Shared.kdbx"));
    assert_eq!(bench.text_in(NAME), "Example.kdbx");
    // Enter takes the file, and once more goes on.
    bench.key(Key::Return);
    assert_eq!(bench.text_in(NAME), "Shared.kdbx");
    assert_eq!(step(&bench), Some(SetupStep::Folders));
    bench.enter(NAME, "Example");
    bench.key(Key::Home);
    bench.key(Key::Return);
    bench.key(Key::Tab);
    bench.type_text("2");
    assert!(bench.text_in(NAME).contains('2'), "{}", bench.text_in(NAME));
    bench.key(Key::Return);
    is_synced(&bench);
    let names = home.disk().names().join(" ");
    assert!(
        names.contains("Family/Old/") && names.contains('2'),
        "{names}"
    );
}

/// The first click opens a folder. The other one of a double click does not open
/// whatever is below the mouse then.
#[test]
fn a_double_click_opens_one_folder() {
    let (_home, bench) = begin("Choose file…");
    let row = || bench.elements(ROWS).remove(0);
    bench.select_on_top("Family");
    for _ in 0..2 {
        // The folder is there already when the second click comes.
        bench.click_at(&row(), 1);
        assert_eq!(way(&bench), ["Family", "Old"]);
    }
    bench.redraw();
    bench.redraw();
    bench.click_at(&row(), 1);
    assert_eq!(way(&bench), ["Family", "Old", "Older"]);
}

/// A finger that moves the list opens nothing.
#[test]
fn a_finger_opens_a_folder_and_moves_the_list() {
    let (home, bench) = begin("Choose file…");
    let names: Vec<String> = (0..30).map(|number| format!("Zoo/{number:02}")).collect();
    home.add_folders(&names.iter().map(String::as_str).collect::<Vec<_>>());
    bench.resize(PHONE);
    let row = |name: &str| {
        let rows = bench.elements(ROWS).into_iter();
        let mut rows = rows.filter(|row| row.accessible_label().is_some_and(|it| it == name));
        rows.next()
    };
    bench.tap(&row("Zoo").unwrap());
    assert_eq!(way(&bench), ["Zoo"]);
    let height = row("00").unwrap().size().height;
    assert!(height >= 48.0, "{height}");
    bench.swipe_from(middle(&row("02").unwrap()), -90.0);
    assert_eq!(way(&bench), ["Zoo"]);
    assert!(row("00").is_none(), "the list has moved");
    bench.tap(&row("03").unwrap());
    assert_eq!(way(&bench), ["Zoo", "03"]);
}

#[test]
fn the_path_can_be_typed() {
    let (home, bench) = begin("Choose file…");
    // The field is closed at first, and it follows what is chosen in the list.
    assert!(!bench.has(PATH));
    bench.select_on_top("Family");
    bench.select_on_top("Shared.kdbx");
    bench.press(TYPE);
    assert_eq!(bench.text_in(PATH), "Family/Shared.kdbx");
    // What was typed counts.
    bench.enter(PATH, "Family/Missing.kdbx");
    assert_eq!(bench.marked(ROWS), None);
    bench.press(USE);
    assert_eq!(problem(&bench), ["path", "setup-missing"]);
    assert_eq!(step(&bench), Some(SetupStep::Folders));
    // Without the field, or after a click, it is the list again.
    bench.press(TYPE);
    assert!(!bench.is_enabled(USE) && problem(&bench)[1].is_empty());
    bench.press(TYPE);
    assert_eq!(bench.text_in(PATH), "");
    bench.enter(PATH, "Family/Missing.kdbx");
    bench.select_on_top("Shared.kdbx");
    assert_eq!(bench.text_in(PATH), "Family/Shared.kdbx");
    bench.enter(PATH, "Family/");
    bench.press(USE);
    assert_eq!(problem(&bench), ["path", "setup-path-is-folder"]);
    bench.enter(PATH, "/Family/Shared.kdbx");
    bench.press(USE);
    is_synced(&bench);
    assert_eq!(
        home.disk().names(),
        ["Family/Shared.kdbx", "Family/notes.txt"]
    );
}

#[test]
fn a_new_file_can_be_typed_with_its_path() {
    let (home, bench) = begin("Choose place…");
    bench.press(TYPE);
    assert_eq!(bench.text_in(PATH), "Example.kdbx");
    bench.enter(PATH, "Family/Shared");
    bench.press(CREATE);
    assert_eq!(problem(&bench), ["path", "setup-exists"]);
    assert!(bench.has(USE));
    bench.enter(PATH, "Zoo/Typed");
    bench.press(CREATE);
    is_synced(&bench);
    assert!(home.disk().get("Zoo/Typed.kdbx").is_some());
}

#[test]
fn a_typed_file_that_is_there_can_be_used() {
    let (home, bench) = begin("Choose place…");
    bench.press(TYPE);
    bench.enter(PATH, "Family/Shared");
    bench.press(CREATE);
    bench.press(USE);
    is_synced(&bench);
    let names = ["Family/Shared.kdbx", "Family/notes.txt"];
    assert_eq!(home.disk().names(), names);
}

/// Whoever goes back to the login comes to the same folder and the same file.
#[test]
fn the_choice_is_still_there_after_a_correction() {
    let (home, bench) = begin("Choose file…");
    bench.select_on_top("Family");
    bench.select_on_top("Shared.kdbx");
    let connect_again = || {
        bench.press("Back");
        assert_eq!(step(&bench), Some(SetupStep::Fields));
        bench.press("Connect");
        assert_eq!(step(&bench), Some(SetupStep::Folders));
    };
    connect_again();
    assert_eq!(way(&bench), ["Family"]);
    assert_eq!(bench.marked(ROWS).as_deref(), Some("Shared.kdbx"));
    assert!(bench.is_enabled(USE) && !bench.has(PATH));
    // A path that the list does not have stays in its field.
    for (path, folder) in [("Family/New.kdbx", 1), ("Gone/New.kdbx", 0)] {
        bench.press(TYPE);
        bench.enter(PATH, path);
        connect_again();
        assert_eq!((way(&bench).len(), &*bench.text_in(PATH)), (folder, path));
        assert!(bench.is_enabled(USE));
        bench.press(TYPE);
    }
    // Another server has other folders.
    bench.press(TYPE);
    bench.enter(PATH, "Family/Shared.kdbx");
    bench.press("Back");
    let elsewhere = home.dav.typed("").replace("127.0.0.1", "localhost");
    bench.enter("Address of the server", &format!("{elsewhere}/dav"));
    bench.press("Connect");
    bench.press("Use this certificate");
    assert_eq!((way(&bench).len(), bench.has(PATH)), (0, false));
}

#[test]
fn a_server_that_hides_its_folders_is_no_dead_end() {
    let home = Home::new();
    home.disk().quirks.hides_content = true;
    let bench = home.start();
    bench.create_database("Example");
    home.show_folders(&bench, "Choose place…");
    assert_eq!(problem(&bench), ["", ""]);
    assert!(bench.has_text("The server does not let this user see what is in this folder."));
    // The field for the path is open.
    bench.enter(PATH, "Hidden.kdbx");
    bench.press(CREATE);
    is_synced(&bench);
    assert!(home.disk().get("Hidden.kdbx").is_some());
}

#[test]
fn a_folder_that_shows_nothing_can_still_take_a_file() {
    let (home, bench) = begin("Choose place…");
    home.disk().quirks.hides_content = true;
    bench.select_on_top("Zoo");
    assert!(bench.has_text("The server does not let this user see what is in this folder."));
    assert_eq!(bench.text_in(PATH), "Zoo/Example.kdbx");
    bench.press(CREATE);
    is_synced(&bench);
    assert!(home.disk().get("Zoo/Example.kdbx").is_some());
}

#[test]
fn a_folder_without_anything_and_one_that_is_gone() {
    let (home, bench) = begin("Choose place…");
    bench.select_on_top("Empty");
    assert!(bench.has_text("There are no folders and no KDBX files here."));
    // Something can be created here all the same.
    assert!(bench.is_enabled(CREATE));
    bench.key(Key::Backspace);
    home.disk().folders.remove("Zoo/");
    bench.select_on_top("Zoo");
    assert!(bench.has_text("This folder is no longer on the server."));
    assert_eq!(
        (way(&bench), problem(&bench)[1].len()),
        (vec!["Zoo".into()], 0)
    );
    // The others are still there, over the same connection.
    bench.key(Key::Backspace);
    assert_eq!(bench.rows(ROWS), ["Empty", "Family"]);
}

#[test]
fn of_very_many_folders_the_first_ones_are_shown() {
    let (home, bench) = begin("Choose file…");
    let note = "Only the first 1,000 are shown.";
    let names: Vec<String> = (0..1_001)
        .map(|number| format!("Zoo/{number:04}"))
        .collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    home.add_folders(&names[1..]);
    bench.select_on_top("Zoo");
    assert!(!bench.has_text(note));
    bench.key(Key::Backspace);
    home.add_folders(&names[..1]);
    bench.select_on_top("Zoo");
    assert!(bench.has_text(note));
    assert_eq!(page(&bench).get_items().row_count(), 1_000);
    // The last one comes into sight.
    bench.key(Key::End);
    assert_eq!(bench.marked(ROWS).as_deref(), Some("0999"));
    // The next folder begins at its first row.
    bench.key(Key::Backspace);
    bench.select_on_top("Family");
    assert_eq!(bench.rows(ROWS), ["Old", "Shared.kdbx"]);
}

/// A click on another folder counts, and the answer for the one before is dropped.
/// Nobody signs in anew for it.
#[test]
fn the_folder_that_was_clicked_last_is_shown() {
    let (home, bench) = begin("Choose file…");
    home.dav.logins();
    let gate = Arc::new(Mutex::new(()));
    let closed = home.hold(&gate);
    let click = |row: i32| {
        page(&bench).invoke_open_item(row);
        bench.redraw();
    };
    // Family, twice, then Zoo, then Empty.
    for row in [1, 1, 2, 0] {
        click(row);
        assert!(page(&bench).get_busy());
        assert_eq!(way(&bench), [""; 0], "the old rows stay");
    }
    drop(closed);
    bench.settle();
    assert_eq!(way(&bench), ["Empty"]);
    assert_eq!(home.dav.logins(), 2, "one for each folder that was asked");
}

#[test]
fn waiting_for_a_folder_can_be_stopped() {
    let (home, bench) = begin("Choose file…");
    let gate = Arc::new(Mutex::new(()));
    let closed = home.hold(&gate);
    page(&bench).invoke_open_item(1);
    bench.redraw();
    assert!(bench.has_text("KeeMesh is asking the server…"));
    assert!(!bench.has("Back"));
    bench.press("Cancel");
    assert_eq!(step(&bench), Some(SetupStep::Folders));
    assert_eq!(bench.rows(ROWS), ["Empty", "Family", "Zoo"]);
    drop(closed);
    bench.settle();
    assert_eq!(way(&bench), [""; 0], "the answer comes too late");
    bench.select_on_top("Zoo");
    assert_eq!(way(&bench), ["Zoo"]);
    // The same while the chosen file is looked at.
    bench.key(Key::Backspace);
    bench.select_on_top("Family");
    bench.select_on_top("Shared.kdbx");
    let closed = home.hold(&gate);
    bench.start_to_press(USE);
    bench.press("Cancel");
    assert_eq!(step(&bench), Some(SetupStep::Folders));
    drop(closed);
    bench.settle();
    assert_eq!(step(&bench), Some(SetupStep::Folders));
    bench.press(USE);
    is_synced(&bench);
}

/// NET-24: after a refusal nothing more is sent before the user has done something.
#[test]
fn a_login_that_is_refused_on_the_way_is_sent_once() {
    let (home, bench) = begin("Choose file…");
    home.dav.door().password = "another one";
    home.dav.logins();
    let gate = Arc::new(Mutex::new(()));
    let closed = home.hold(&gate);
    for row in [1, 2] {
        page(&bench).invoke_open_item(row);
        bench.redraw();
    }
    drop(closed);
    bench.settle();
    assert_eq!(step(&bench), Some(SetupStep::Fields));
    assert_eq!(problem(&bench), ["password", "target-sign-in-refused"]);
    assert_eq!(home.dav.logins(), 1);
    assert_eq!(bench.text_in("User name"), USER);
    bench.run(Command::Lock);
    assert_eq!((step(&bench), way(&bench).len()), (None, 0));
}

/// Somebody has copied the address of the file itself.
#[test]
fn an_address_with_a_file_needs_no_folders() {
    let (home, bench) = begin("Choose place…");
    bench.press("Back");
    let address = format!("{}/dav/Family/Shared.kdbx", home.dav.typed(""));
    bench.enter("Address of the server", &address);
    bench.press("Connect");
    bench.press("Use this certificate");
    assert_eq!(step(&bench), Some(SetupStep::Fields));
    assert_eq!(problem(&bench), ["address", "setup-exists"]);
    bench.press(USE);
    is_synced(&bench);
}
