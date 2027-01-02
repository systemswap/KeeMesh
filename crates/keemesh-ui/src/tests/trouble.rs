//! Files that cannot be written. Nothing may get lost, and the window never
//! says that something is saved when it is not (DB-07, DB-08, SEC-03).

use keemesh_platform::testing::TestFolder;
use slint::{ComponentHandle, Model};

use super::{
    bench::{Bench, LONG, TwoHoursAhead, open_on_shelf, start_again},
    sample,
};
use crate::generated::{Command, Page, PathDialog, Question, Shell, StartPage};

/// The message that the last changes are not in the file.
pub(super) fn says_not_saved(bench: &Bench) -> bool {
    bench
        .names()
        .iter()
        .any(|name| name.starts_with("Your last changes are not saved yet."))
}

/// The message on the page of a locked database that names the copy.
pub(super) fn says_rescued(bench: &Bench) -> bool {
    bench
        .names()
        .iter()
        .any(|name| name.contains("They are safe in a copy"))
}

#[test]
fn a_save_that_fails_is_said_until_one_succeeds() {
    let (bench, path) = open_on_shelf(Vec::new());
    let blocked = bench.block_folder("shelf");
    bench.add_entry("One");
    assert!(says_not_saved(&bench));
    // Working on does not hide the message, and neither does a second try.
    bench.select("Example");
    bench.add_entry("Two");
    bench.press("Try again");
    assert!(says_not_saved(&bench));
    assert_eq!(sample::titles_in(&path), Vec::<String>::new());

    // It is tried again without the user.
    drop(blocked);
    bench.wait(31);
    assert!(!says_not_saved(&bench));
    assert_eq!(sample::titles_in(&path), ["One", "Two"]);
}

/// The user looks for the reason where the message sends them.
#[cfg(unix)]
#[test]
fn a_protected_file_is_not_blamed_on_its_folder() {
    use std::os::unix::fs::PermissionsExt;
    let (bench, path) = open_on_shelf(Vec::new());
    let set_mode = |mode| std::fs::set_permissions(&path, PermissionsExt::from_mode(mode));
    set_mode(0o400).unwrap();
    bench.add_entry("One");
    assert!(says_not_saved(&bench) && bench.has_text("The file is write-protected."));
    set_mode(0o600).unwrap();
    bench.press("Try again");
    assert!(!says_not_saved(&bench));
    let _blocked = bench.block_folder("shelf");
    bench.add_entry("Two");
    assert!(bench.has_text("You have no permission to write to this folder."));
}

#[test]
fn the_user_can_try_again_at_once() {
    let (bench, path) = open_on_shelf(Vec::new());
    let blocked = bench.block_folder("shelf");
    bench.add_entry("One");
    drop(blocked);
    bench.press("Try again");
    assert!(!says_not_saved(&bench));
    assert_eq!(sample::titles_in(&path), ["One"]);
}

#[test]
fn a_copy_in_another_place_does_not_count_as_saved() {
    let place = TestFolder::new();
    let copy = place.path().join("copy.kdbx");
    let (bench, path) = open_on_shelf(vec![Some(copy.clone())]);
    let blocked = bench.block_folder("shelf");
    bench.add_entry("One");
    bench.press("Save copy as…");
    assert_eq!(sample::titles_in(&copy), ["One"]);
    assert!(says_not_saved(&bench));
    drop(blocked);
    assert_eq!(sample::titles_in(&path), Vec::<String>::new());
}

#[test]
fn an_automatic_lock_that_cannot_save_puts_the_changes_into_a_copy() {
    let (bench, path) = open_on_shelf(Vec::new());
    let blocked = bench.block_folder("shelf");
    bench.add_entry("One");
    bench.wait(LONG);
    assert_eq!(
        (bench.question(), bench.page()),
        (Question::None, Page::Unlock)
    );
    assert!(says_rescued(&bench));
    drop(blocked);
    let data = bench.folder.path().join("data");
    let files = std::fs::read_dir(data).unwrap();
    let copies: Vec<_> = files
        .map(|file| file.unwrap().path())
        .filter(|file| file.extension().is_some_and(|end| end == "kdbx"))
        .collect();
    assert_eq!(copies.len(), 1);
    assert_eq!(sample::titles_in(&copies[0]), ["One"]);
    assert_eq!(sample::titles_in(&path), Vec::<String>::new());

    // It is still said at the next start, until the user has read it.
    start_again(&bench.folder, move |bench| {
        bench.press("Example");
        assert!(says_rescued(bench));
        bench.press("Understood");
        assert!(!says_rescued(bench));
        bench.unlock();
        assert!(bench.has("Open this file"));
    });
}

#[test]
fn the_file_of_another_program_is_not_overwritten() {
    let (bench, path) = open_on_shelf(Vec::new());
    sample::create_other(&path);
    let other = std::fs::read(&path).unwrap();
    bench.add_entry("One");
    assert_eq!(std::fs::read(&path).unwrap(), other);
    let shelf = std::fs::read_dir(path.parent().unwrap()).unwrap();
    let beside = shelf
        .map(|file| file.unwrap().path())
        .find(|file| *file != path)
        .unwrap();
    assert_eq!(sample::titles_in(&beside), ["One"]);
    let name = beside.file_name().unwrap().to_str().unwrap();
    let names = bench.names();
    let message = names
        .iter()
        .find(|message| message.starts_with("Another program has changed"));
    assert!(message.unwrap().contains("Example.kdbx") && message.unwrap().contains(name));
    // Later changes go into the same file, and both are in the list.
    bench.add_entry("Two");
    assert_eq!(sample::titles_in(&beside), ["One", "Two"]);
    assert_eq!(std::fs::read(&path).unwrap(), other);
    bench.run(Command::StartPage);
    let listed = bench.window.global::<StartPage>().get_databases();
    assert_eq!(listed.row_count(), 2);
}

#[test]
fn an_automatic_lock_saves_what_is_in_the_editor() {
    let (bench, path) = open_on_shelf(Vec::new());
    bench.press("New entry");
    bench.type_text("Half an ent\u{7}ry");
    bench.select_tab("Fields and files");
    bench.press("Add field");
    bench.enter("Value of New field", "a value without a name");
    bench.wait(LONG);
    assert_eq!(
        (bench.question(), bench.page()),
        (Question::None, Page::Unlock)
    );
    sample::read(&path, |database| {
        assert_eq!(sample::titles(database), ["Half an entry"]);
        let fields = &database.root.entries[0].current.fields;
        assert!(
            fields
                .iter()
                .any(|field| field.value.expose() == "a value without a name")
        );
    });
}

#[test]
fn an_automatic_lock_saves_a_group_that_is_being_edited() {
    let (bench, path) = open_on_shelf(Vec::new());
    bench.run(Command::NewGroup);
    bench.type_text("Half a group");
    bench.wait(LONG);
    assert_eq!(
        (bench.question(), bench.page()),
        (Question::None, Page::Unlock)
    );
    assert!(!bench.has("Half a group"));
    sample::read(&path, |database| {
        assert_eq!(database.root.groups[0].name(), "Half a group")
    });
}

#[test]
fn moving_the_mouse_or_typing_keeps_the_database_open() {
    let (bench, _) = open_on_shelf(Vec::new());
    for _ in 0..4 {
        bench.wait(LONG / 2);
        bench.key(slint::platform::Key::DownArrow);
    }
    assert_eq!(bench.page(), Page::Main);
    bench.wait(LONG);
    assert_eq!(bench.page(), Page::Unlock);
}

#[test]
fn a_copy_never_replaces_a_file_and_leads_back_to_the_dialog() {
    let place = TestFolder::new();
    let [taken, free] = ["taken.kdbx", "free.kdbx"].map(|name| place.path().join(name));
    std::fs::write(&taken, b"something else").unwrap();
    let answers = vec![Some(taken.clone()), Some(free.clone())];
    let (bench, _) = open_on_shelf(answers);
    let save_copy = || {
        bench.window.global::<Shell>().invoke_save_copy();
        bench.settle();
    };
    let says_why = |bench: &Bench| {
        let names = bench.names();
        let mut names = names.iter();
        names.any(|name| name.contains("a copy never replaces one. Choose another name."))
    };
    save_copy();
    assert!(says_why(&bench));
    assert_eq!(std::fs::read(&taken).unwrap(), b"something else");
    bench.press("Choose another name…");
    assert!(!says_why(&bench));
    assert_eq!(sample::titles_in(&free), Vec::<String>::new());

    // Where the program asks for the path itself, the dialog stays open.
    save_copy();
    let dialog = bench.window.global::<PathDialog>();
    dialog.set_path(taken.to_str().unwrap().into());
    dialog.invoke_accept();
    bench.settle();
    assert!(dialog.get_open() && says_why(&bench));
}

#[test]
fn the_name_of_a_copy_has_the_time_and_works_everywhere() {
    let (bench, path) = open_on_shelf(Vec::new());
    let (before, now) = (TwoHoursAhead::minute(), || {
        bench.window.global::<Shell>().invoke_save_copy();
        bench.settle();
        bench.window.global::<PathDialog>().get_path()
    });
    let suggested = std::path::PathBuf::from(now().as_str());
    assert_eq!(suggested.parent(), path.parent());
    let name = suggested.file_name().unwrap().to_str().unwrap();
    let expected = |minute: &str| format!("Example {}.kdbx", minute.replace(':', "-"));
    // The minute can end just now.
    let minutes = [before, TwoHoursAhead::minute()];
    assert!(
        minutes.iter().any(|minute| name == expected(minute)),
        "{name}"
    );
    assert!(!name.contains([':', '/', '\\', '?', '*', '"', '<', '>', '|']));
}
