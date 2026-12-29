//! A new database gets only a name that is possible on every device (DB-11). The
//! program says what is wrong, and the user corrects it. Nothing is written before.

use std::{
    ffi::OsStr,
    fs,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::Arc,
};

use keemesh_core::{kdbx::Attachment, secret::SecretBytes};
use keemesh_platform::testing::TestFolder;
use slint::{ComponentHandle, Model, platform::Key};

use super::{
    bench::{Bench, Setup, fill, open_filled_on_shelf, open_on_shelf},
    central::{FILE, choose_central, create_central, state},
    sample,
};
use crate::generated::{
    Command, DatabaseSettings, Dialog, LoadCentral, NewDatabase, Page, PathDialog, Question, Shell,
    Topic,
};

/// All that are not allowed, as the message lists them.
const ALL: &str = r#"< > : " / \ | ? *"#;
/// What the dialog says if the system has none for files.
const NO_DIALOG: &str = "This system offers no dialog for choosing files. Enter the path instead.";
const CORRECT_IT: &str = "This file name does not work on every device. Change it, so that the \
    database can be used on Windows, Linux and Android.";

fn files_below(folder: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(files_below(&path));
        } else {
            files.push(path);
        }
    }
    files.sort();
    files
}

/// The files with the databases, without the configuration.
fn databases(bench: &Bench) -> Vec<PathBuf> {
    let mut files = files_below(bench.folder.path());
    files.retain(|file| !file.starts_with(bench.folder.path().join("config")));
    files
}

fn dialog(bench: &Bench) -> PathDialog<'_> {
    bench.window.global::<PathDialog>()
}

fn problem(bench: &Bench) -> (String, String) {
    let page = dialog(bench);
    (page.get_problem().into(), page.get_problem_detail().into())
}

fn topics(bench: &Bench) -> Vec<Topic> {
    let notices = bench.window.global::<Shell>().get_notices();
    notices.iter().map(|notice| notice.topic).collect()
}

/// Chooses a name in the dialog of the system that is not possible, goes back, and
/// chooses it again to correct it. `begin` opens the dialog. Returns the new path.
fn choose_and_correct(bench: &Bench, folder: &Path, begin: impl Fn()) -> PathBuf {
    let (before, page) = (databases(bench), bench.page());
    let under = bench.window.global::<Shell>().get_dialog();
    let wrong = folder.join("Our?new: one?.kdbx");
    let choose = || {
        bench.dialog.answer_later(vec![wrong.clone()]);
        begin();
        assert!(dialog(bench).get_open());
        assert_eq!(dialog(bench).get_path(), wrong.to_str().unwrap());
        let code = "file-name-characters".to_owned();
        assert_eq!(problem(bench), (code, "? :".to_owned()));
        assert!(bench.has(CORRECT_IT) && !bench.has(NO_DIALOG));
        assert!(bench.has(&format!(
            "These characters are not possible in a file name:  ? :  – Not allowed are  {ALL}"
        )));
        assert_eq!(databases(bench), before);
    };
    choose();
    bench.key(Key::Escape);
    assert!(!dialog(bench).get_open());
    assert_eq!(databases(bench), before);
    assert_eq!(bench.page(), page);
    assert_eq!(bench.window.global::<Shell>().get_dialog(), under);

    choose();
    // Another one that is not possible either.
    dialog(bench).set_path(folder.join("nul").to_str().unwrap().into());
    bench.press_on_top("Save");
    let code = "file-name-reserved".to_owned();
    assert_eq!(problem(bench), (code, "nul".to_owned()));
    assert!(bench.has("Windows keeps the name “nul” for itself. Choose another name."));
    assert_eq!(databases(bench), before);
    // Nobody has asked whether a file may be replaced.
    dialog(bench).set_path(before[0].to_str().unwrap().into());
    bench.press_on_top("Save");
    assert!(problem(bench).0.ends_with("-exists"));
    let right = folder.join("Our new one.kdbx");
    dialog(bench).set_path(right.with_extension("").to_str().unwrap().into());
    bench.press_on_top("Save");
    assert!(!dialog(bench).get_open());
    right
}

/// An open database, and an empty folder for new files.
fn open() -> (Bench, PathBuf, PathBuf) {
    let (bench, path) = open_on_shelf(Vec::new());
    bench.add_entry("Mail");
    let new = bench.folder.path().join("new");
    fs::create_dir(&new).unwrap();
    (bench, path, new)
}

/// A database that is there under this name, opened by the program.
fn open_named(name: &OsStr) -> (Bench, PathBuf) {
    let folder = Arc::new(TestFolder::new());
    let shelf = folder.path().join("shelf");
    fs::create_dir(&shelf).unwrap();
    let path = shelf.join(name);
    sample::create(&path, "Example", |_, _| Ok(()));
    let bench = Bench::with(folder, Setup::default());
    bench.desk.borrow_mut().open_at_start(path.clone());
    bench.settle();
    (bench, path)
}

#[test]
fn the_name_of_a_new_database_is_corrected() {
    let bench = Bench::new();
    let new = bench.folder.path().join("new");
    fs::create_dir(&new).unwrap();
    fs::write(new.join("Another.kdbx"), "").unwrap();
    bench.press("New database");
    bench.type_text("Family");
    let page = || bench.window.global::<NewDatabase>();
    let suggested = page().get_path();
    bench.dialog.answer_later(vec![new.join("a|b")]);
    bench.press("Choose…");
    bench.press_on_top("Cancel");
    assert_eq!(page().get_path(), suggested);
    let right = choose_and_correct(&bench, &new, || bench.press("Choose…"));
    assert_eq!(page().get_path(), right.to_str().unwrap());
    assert!(!right.exists());
    bench.type_password("Master password", sample::PASSWORD);
    bench.type_password("Repeat master password", sample::PASSWORD);
    bench.press("Create");
    assert_eq!(bench.question(), Question::SetUpCentral);
    assert!(right.exists());
}

/// The page has a field of its own for the path, so the message is there.
#[test]
fn a_path_that_is_typed_for_a_new_database_is_refused_at_its_field() {
    let bench = Bench::new();
    let new = bench.folder.path().join("new");
    fs::create_dir(&new).unwrap();
    bench.press("New database");
    bench.type_text("Family");
    bench.type_password("Master password", sample::PASSWORD);
    bench.type_password("Repeat master password", sample::PASSWORD);
    let page = || bench.window.global::<NewDatabase>();
    for (name, code, text) in [
        (
            "Fam*ily.kdbx",
            "file-name-characters",
            &*format!(
                "This character is not possible in a file name:  *  – Not allowed are  {ALL}"
            ),
        ),
        (
            "Fam\tily.kdbx",
            "file-name-control",
            &*format!(
                "The file name contains invisible control characters, such as a line break or a \
                 tab. They are not allowed, and neither are  {ALL}"
            ),
        ),
        (
            "Fam\tily|.kdbx",
            "file-name-characters-and-control",
            &*format!(
                "These characters are not possible in a file name:  | and invisible control \
                 characters, such as a line break or a tab  – Not allowed are  {ALL}"
            ),
        ),
        (
            "con",
            "file-name-reserved",
            "Windows keeps the name “con” for itself. Choose another name.",
        ),
        (
            " Family.kdbx",
            "file-name-space-at-start",
            "A file name cannot begin with a space.",
        ),
        (
            "Family.",
            "file-name-dot-at-end",
            "A file name cannot end with a dot.",
        ),
        (
            "..",
            "file-name-missing",
            "The name of the file is missing.",
        ),
        (
            "Fam\u{FFFD}ily.kdbx",
            "file-name-unreadable",
            "The file name contains characters that cannot be read. Enter it anew.",
        ),
        // The extension that is added counts as well.
        (
            &*"a".repeat(251),
            "file-name-too-long",
            "The file name is too long. It can have 255 characters at most, and letters such as \
             “ä” count twice or more.",
        ),
    ] {
        bench.enter("File", new.join(name).to_str().unwrap());
        bench.press("Create");
        assert_eq!(page().get_path_problem(), code, "{name:?}");
        assert!(bench.has(text), "{name:?}: {:#?}", bench.names());
        assert_eq!(bench.page(), Page::NewDatabase);
        assert!(!dialog(&bench).get_open());
        assert!(databases(&bench).is_empty());
    }
    let longest = new.join("a".repeat(250));
    bench.enter("File", longest.to_str().unwrap());
    assert_eq!(page().get_path_problem(), "");
    assert_eq!(page().get_path_problem_detail(), "");
    bench.press("Create");
    assert_eq!(bench.question(), Question::SetUpCentral);
    assert_eq!(databases(&bench), [longest.with_extension("kdbx")]);
}

#[test]
fn the_name_of_a_copy_is_corrected() {
    let (bench, _, new) = open();
    let copy = choose_and_correct(&bench, &new, || {
        bench.window.global::<Shell>().invoke_save_copy();
        bench.settle();
    });
    assert_eq!(sample::titles_in(&copy), ["Mail"]);
    assert_eq!(topics(&bench), [Topic::CopySaved]);
}

#[test]
fn the_name_of_a_new_central_file_is_corrected() {
    let (bench, _, new) = open();
    bench.run(Command::DatabaseSettings);
    let central = choose_and_correct(&bench, &new, || {
        bench.press("Choose place…");
        bench.press(FILE);
    });
    assert_eq!(state(&bench), "synced");
    assert_eq!(sample::titles_in(&central), ["Mail"]);
    assert_eq!(topics(&bench), []);
}

#[test]
fn the_name_at_a_new_place_is_corrected() {
    let (bench, path, new) = open();
    bench.run(Command::DatabaseSettings);
    let settings = || bench.window.global::<DatabaseSettings>().get_path();
    let to = choose_and_correct(&bench, &new, || {
        bench.press("Change place…");
        assert_eq!(settings(), path.to_str().unwrap());
    });
    assert_eq!(settings(), to.to_str().unwrap());
    assert_eq!(sample::titles_in(&to), ["Mail"]);
}

#[test]
fn the_name_of_a_working_copy_is_corrected() {
    let bench = Bench::new();
    let new = bench.folder.path().join("new");
    fs::create_dir(&new).unwrap();
    let central = new.join("Shared.kdbx");
    sample::create(&central, "Example", |_, _| Ok(()));
    bench.dialog.answer_later(vec![central]);
    bench.press("Load central database");
    bench.press(FILE);
    let page = || bench.window.global::<LoadCentral>();
    let suggested = page().get_path();
    // What is typed into the field is refused there.
    let typed = new.join("Fam?ily.kdbx");
    bench.enter("Place of the local KDBX database", typed.to_str().unwrap());
    bench.press("Load");
    assert_eq!(page().get_path_problem(), "file-name-characters");
    assert_eq!(page().get_path_problem_detail(), "?");
    assert!(bench.has(&format!(
        "This character is not possible in a file name:  ?  – Not allowed are  {ALL}"
    )));
    assert_eq!(databases(&bench).len(), 1);
    bench.enter("Place of the local KDBX database", &suggested);
    assert_eq!(page().get_path_problem(), "");
    let right = choose_and_correct(&bench, &new, || bench.press("Choose…"));
    assert_eq!(page().get_path(), right.to_str().unwrap());
    bench.press("Load");
    assert_eq!(bench.page(), Page::Unlock);
    assert!(right.exists());
    assert_eq!(topics(&bench), []);
}

/// The system has no dialog for files, so the path is typed from the start.
#[test]
fn a_name_that_is_typed_without_a_dialog_is_refused_as_well() {
    let (bench, _, new) = open();
    let before = databases(&bench);
    bench.window.global::<Shell>().invoke_save_copy();
    bench.settle();
    assert!(bench.has(NO_DIALOG) && !bench.has(CORRECT_IT));
    dialog(&bench).set_path(new.join("a<b>.kdbx").to_str().unwrap().into());
    bench.press_on_top("Save");
    assert_eq!(problem(&bench).1, "< >");
    assert!(bench.has(NO_DIALOG));
    assert_eq!(databases(&bench), before);
    dialog(&bench).set_path(new.join("a b.kdbx").to_str().unwrap().into());
    bench.press_on_top("Save");
    assert!(new.join("a b.kdbx").exists());
}

#[test]
fn a_name_that_is_no_text_is_refused() {
    let (bench, _, new) = open();
    let before = databases(&bench);
    let wrong = new.join(OsStr::from_bytes(b"F\xE4milie.kdbx"));
    bench.dialog.answer_later(vec![wrong]);
    bench.window.global::<Shell>().invoke_save_copy();
    bench.settle();
    assert_eq!(problem(&bench).0, "file-name-unreadable");
    // Not even with the sign that is shown for the lost letter.
    bench.press_on_top("Save");
    assert_eq!(problem(&bench).0, "file-name-unreadable");
    assert_eq!(databases(&bench), before);
}

/// The database was locked while the dialog of the system was open.
#[test]
fn nobody_is_asked_about_a_name_for_a_database_that_is_locked() {
    let (bench, _, new) = open();
    let before = databases(&bench);
    let wrong = new.join("a?.kdbx");
    bench.run(Command::DatabaseSettings);
    bench.dialog.answer_later(vec![wrong.clone()]);
    bench.window.global::<DatabaseSettings>().invoke_relocate();
    bench.run(Command::Lock);
    assert_eq!(bench.page(), Page::Unlock);
    assert!(!dialog(&bench).get_open());
    assert_eq!(topics(&bench), []);
    bench.unlock();
    bench.dialog.answer_later(vec![wrong]);
    bench.window.global::<Shell>().invoke_save_copy();
    bench.run(Command::Lock);
    assert!(!dialog(&bench).get_open());
    assert!(bench.has("The database is locked."));
    assert_eq!(databases(&bench), before);
}

#[test]
fn an_attachment_can_have_every_name() {
    let folder = TestFolder::new();
    let file = folder.path().join("what?: con");
    let (bench, _) = open_filled_on_shelf(vec![Some(file.clone())], |database, now| {
        let group = database.root.uuid;
        let usual = sample::usual("One", "anna", "https://one.example", 0);
        sample::entry(database, group, &usual, now, |version| {
            let content = SecretBytes::from(b"first".to_vec());
            version.set_attachment("a?.txt", Attachment::new(content, false));
            Ok(())
        })?;
        Ok(())
    });
    bench.select("One");
    bench.press("Save a?.txt as…");
    assert!(!dialog(&bench).get_open());
    assert_eq!(fs::read(&file).unwrap(), b"first");
    assert_eq!(topics(&bench), []);
}

/// Nobody is locked out of a database because of its name.
#[test]
fn a_file_with_such_a_name_is_opened_with_a_hint_and_can_be_renamed() {
    let (bench, path) = open_named(OsStr::new("Our: family?.kdbx"));
    assert_eq!(topics(&bench), []);
    bench.unlock();
    assert_eq!(topics(&bench), [Topic::NameNotEverywhere]);
    let hint = "The file name “{}” does not work on every device (Windows, Linux, Android). To \
        change it, use “Change place…” in the settings of the database.";
    assert!(bench.has(&fill(hint, &["Our: family?.kdbx"])));
    // It is said once for each opening, and saves work as always.
    bench.press("Close message");
    bench.add_entry("Mail");
    assert_eq!(sample::titles_in(&path), ["Mail"]);
    assert_eq!(topics(&bench), []);
    bench.run(Command::Lock);
    assert_eq!(topics(&bench), []);
    bench.unlock();
    assert_eq!(topics(&bench), [Topic::NameNotEverywhere]);

    // The message leads to the page, and the name that is suggested there works.
    bench.press("Show…");
    assert_eq!(bench.page(), Page::DatabaseSettings);
    let to = path.with_file_name("Our family.kdbx");
    bench.dialog.answer_later(vec![to.clone()]);
    bench.press("Change place…");
    let request = bench.dialog.requests().pop().unwrap();
    assert_eq!(request.file_name.as_deref(), Some("Our family.kdbx"));
    assert_eq!(request.folder.as_deref(), path.parent());
    assert_eq!(sample::titles_in(&to), ["Mail"]);
    assert_eq!(topics(&bench), []);
}

#[test]
fn a_central_file_with_such_a_name_is_used_with_a_hint() {
    let (bench, path, new) = open();
    let central = new.join("Shared?.kdbx");
    fs::copy(&path, &central).unwrap();
    choose_central(&bench, &central);
    assert_eq!(state(&bench), "synced");
    assert_eq!(topics(&bench), [Topic::CentralNameNotEverywhere]);
    let hint = "The name of the central file “{}” does not work on every device (Windows, Linux, \
        Android). KeeMesh does not rename it, because other devices use it.";
    assert!(bench.has(&fill(hint, &["Shared?.kdbx"])));
    assert!(!dialog(&bench).get_open());
    // It goes with the file that it is about.
    create_central(&bench, &new.join("Shared.kdbx"));
    assert_eq!(state(&bench), "synced");
    assert_eq!(topics(&bench), []);
    choose_central(&bench, &central);
    assert_eq!(topics(&bench), [Topic::CentralNameNotEverywhere]);
    bench.press("Stop using it…");
    bench.press("Stop using it");
    assert_eq!(state(&bench), "");
    assert_eq!(topics(&bench), []);
    assert!(central.exists());
}

#[test]
fn a_central_file_with_such_a_name_can_be_loaded() {
    let bench = Bench::new();
    let new = bench.folder.path().join("new");
    fs::create_dir(&new).unwrap();
    let central = new.join("Shared: ours?.kdbx");
    sample::create(&central, "Example", |_, _| Ok(()));
    bench.dialog.answer_later(vec![central.clone()]);
    bench.press("Load central database");
    bench.press(FILE);
    let local = bench.folder.path().join("data").join("Shared ours.kdbx");
    let page = || bench.window.global::<LoadCentral>();
    assert_eq!(page().get_path(), local.to_str().unwrap());
    bench.press("Load");
    assert_eq!(bench.window.global::<Shell>().get_dialog(), Dialog::None);
    assert_eq!(topics(&bench), [Topic::CentralNameNotEverywhere]);
    bench.unlock();
    assert_eq!(topics(&bench), [Topic::CentralNameNotEverywhere]);
    assert_eq!(state(&bench), "synced");
    assert_eq!(databases(&bench), [local, central]);
}

/// Every name that a dialog suggests can be used as it is.
#[test]
fn suggestions_are_possible_everywhere() {
    let (bench, _) = open_named(OsStr::new("a?b|.kdbx"));
    bench.unlock();
    let suggested = |begin: &dyn Fn()| {
        begin();
        bench.settle();
        let name = bench.dialog.requests().pop().unwrap().file_name.unwrap();
        bench.key(Key::Escape);
        name
    };
    let copy = suggested(&|| bench.window.global::<Shell>().invoke_save_copy());
    assert!(copy.starts_with("a b 20"), "{copy}");
    bench.run(Command::DatabaseSettings);
    let page = || bench.window.global::<DatabaseSettings>();
    assert_eq!(suggested(&|| page().invoke_relocate()), "a b.kdbx");
    assert_eq!(suggested(&|| page().invoke_create_central()), "a b.kdbx");
    bench.run(Command::StartPage);
    bench.press("New database");
    let file = || {
        let path = bench.window.global::<NewDatabase>().get_path();
        let path = Path::new(path.as_str());
        path.file_name().unwrap().to_str().unwrap().to_owned()
    };
    for (name, expected) in [
        ("Flüge: Family?", "Flüge Family.kdbx"),
        ("con", "_con.kdbx"),
        (". hidden.", "hidden.kdbx"),
        // Nothing is left of it, so the last one stays.
        ("?", "hidden.kdbx"),
    ] {
        bench.enter("Name", name);
        assert_eq!(file(), expected, "{name}");
    }
}

#[test]
fn the_message_is_there_in_german() {
    let setup = Setup {
        language: Some("de_DE"),
        ..Setup::default()
    };
    let bench = Bench::with(Arc::new(TestFolder::new()), setup);
    bench.press("New database");
    let wrong = bench.folder.path().join("Fam?ilie:.kdbx");
    bench.dialog.answer_later(vec![wrong]);
    bench.press("Choose…");
    assert!(bench.has(&format!(
        "Diese Zeichen gehen im Dateinamen nicht:  ? :  – Nicht erlaubt sind  {ALL}"
    )));
    dialog(&bench).set_path("/a/Fam?ilie.kdbx".into());
    bench.press_on_top("Save");
    assert!(bench.has(&format!(
        "Dieses Zeichen geht im Dateinamen nicht:  ?  – Nicht erlaubt sind  {ALL}"
    )));
}
