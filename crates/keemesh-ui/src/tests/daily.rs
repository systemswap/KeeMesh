//! What is used every day: shortcuts, the clipboard, tabs, the settings, the
//! mouse (UI-13, SEC-10, UI-15).

use std::{fs, path::PathBuf, sync::Arc};

use keemesh_platform::testing::TestFolder;
use slint::{ComponentHandle, Model, platform::Key};

use super::{
    bench::{Bench, LIST, Setup, open_filled_on_shelf, open_on_shelf, start_again, start_again_as},
    sample,
};
use crate::generated::{
    Command, LanguageChoice, Page, Preferences, Question, Schemes, Shell, Theme, ThemeChoice,
};

fn with_an_entry() -> (Bench, PathBuf) {
    open_filled_on_shelf(Vec::new(), |database, now| {
        let root = database.root.uuid;
        sample::group(database, root, "Shopping", 1, now)?;
        let usual = sample::usual("One", "somebody", "https://one.example", 0);
        sample::entry(database, root, &usual, now, |_| Ok(()))?;
        Ok(())
    })
}

#[test]
fn a_password_is_in_the_clipboard_for_a_short_time() {
    let (bench, _) = with_an_entry();
    bench.key(Key::DownArrow);
    bench.control_key('b');
    assert_eq!(bench.clipboard.text().as_deref(), Some("somebody"));
    bench.control_key('c');
    assert_eq!(bench.clipboard.text().as_deref(), Some("Kv7-invented-Rw2"));
    assert_eq!(bench.window.global::<Shell>().get_clipboard_seconds(), 12);
    bench.wait(11);
    assert!(bench.clipboard.text().is_some());
    bench.wait(1);
    assert_eq!(bench.clipboard.text(), None);
    // What another program has copied since then is not touched.
    bench.control_key('c');
    bench.clipboard.put("something else");
    bench.wait(13);
    assert_eq!(bench.clipboard.text().as_deref(), Some("something else"));
}

#[test]
fn locking_empties_the_clipboard() {
    let (bench, _) = with_an_entry();
    for command in [Command::Lock, Command::CloseTab] {
        bench.select("One");
        bench.control_key('c');
        assert!(bench.clipboard.text().is_some());
        bench.run(command);
        assert_eq!(bench.clipboard.text(), None);
        if command == Command::Lock {
            bench.unlock();
        }
    }
}

#[test]
fn a_clipboard_that_does_not_work_is_said() {
    let (bench, _) = with_an_entry();
    bench.clipboard.set_broken(true);
    bench.select("One");
    bench.control_key('c');
    assert!(bench.has("The clipboard is not available."));
}

#[test]
fn the_usual_keys_work_without_a_mouse() {
    let (bench, file) = with_an_entry();
    bench.control_key('i');
    assert_eq!(bench.page(), Page::EntryEditor);
    bench.type_text("Two");
    bench.control_key('s');
    assert_eq!(bench.page(), Page::Main);
    assert_eq!(sample::titles_in(&file), ["One", "Two"]);
    bench.key(Key::F2);
    assert_eq!(bench.text_in("Title"), "Two");
    bench.key(Key::Escape);

    bench.control_key('f');
    bench.type_text("on");
    bench.key(Key::DownArrow);
    bench.control_key('b');
    assert_eq!(bench.clipboard.text().as_deref(), Some("somebody"));
    bench.key(Key::Delete);
    assert_eq!(sample::titles_in(&file), ["Two"]);

    bench.control_key('l');
    assert_eq!(bench.page(), Page::Unlock);
    bench.control_key('w');
    assert_eq!(bench.page(), Page::Start);
}

/// A key in a text field belongs to the text, not to the list behind it.
#[test]
fn keys_in_a_field_do_nothing_else() {
    let (bench, file) = with_an_entry();
    bench.select("One");
    bench.control_key('f');
    bench.type_text("on");
    bench.key(Key::Delete);
    bench.key(Key::Backspace);
    assert_eq!(bench.text_in("Search"), "o");
    assert_eq!(sample::titles_in(&file), ["One"]);
    // Behind a dialog no shortcut works.
    bench.control_key('g');
    bench.control_key('l');
    assert_eq!(bench.page(), Page::Main);
}

#[test]
fn a_file_has_only_one_tab() {
    let (bench, path) = open_on_shelf(Vec::new());
    bench.run(Command::StartPage);
    bench.press("Example");
    bench.desk.borrow_mut().open_at_start(path);
    let count = || bench.window.global::<Shell>().get_tabs().row_count();
    assert_eq!((bench.page(), count()), (Page::Main, 1));
    bench.run(Command::StartPage);
    bench.create_database("Other");
    assert_eq!(count(), 2);
    let title = || bench.window.global::<Shell>().get_window_title();
    let version = env!("CARGO_PKG_VERSION");
    assert_eq!(title(), format!("Other – KeeMesh {version}"));
    bench.run(Command::NextTab);
    assert_eq!(title(), format!("Example – KeeMesh {version}"));
    bench.run(Command::StartPage);
    assert_eq!(title(), format!("KeeMesh {version}"));
}

#[test]
fn a_database_that_is_removed_from_the_list_keeps_its_file() {
    let (bench, path) = open_on_shelf(Vec::new());
    bench.run(Command::CloseTab);
    bench.press("Remove Example from the list");
    assert_eq!(bench.question(), Question::RemoveDatabase);
    bench.press("Remove from the list");
    assert!(!bench.has("Example"));
    assert!(path.exists());
}

/// Everybody is told once that they have to keep a copy themselves (UI-56).
#[test]
fn the_note_before_the_first_use() {
    let setup = Setup {
        is_first_start: true,
        ..Setup::default()
    };
    let bench = Bench::with(Arc::new(TestFolder::new()), setup);
    assert_eq!(bench.question(), Question::FirstNote);
    assert!(!bench.has("Back"));
    // It does not go away without an answer.
    bench.key(Key::Escape);
    assert_eq!(bench.question(), Question::FirstNote);
    // Who does not agree can close the window, and is asked again next time.
    bench.window.invoke_close_asked();
    assert!(bench.desk.borrow().has_quit());
    start_again_as(&bench.folder, true, |bench| {
        assert_eq!(bench.question(), Question::FirstNote);
        // The keyboard is at the button already.
        bench.key(Key::Return);
        assert_eq!(bench.question(), Question::None);
    });
    start_again_as(&bench.folder, true, |bench| {
        assert_eq!(bench.question(), Question::None);
        // It can still be read.
        bench.run(Command::Preferences);
        bench.scroll_to("About KeeMesh");
        bench.scroll_to("More…");
        bench.press("More…");
        assert!(bench.has("Close"));
    });
}

fn colour_scheme(bench: &Bench) -> String {
    let chosen = bench.window.global::<Theme>().get_colour_scheme();
    let schemes = bench.window.global::<Schemes>().get_all();
    let scheme = schemes.row_data(usize::try_from(chosen).unwrap());
    scheme.unwrap().key.into()
}

/// One that is not known, for example from a newer version, is no error.
#[test]
fn an_unknown_colour_scheme_stands_for_the_default() {
    let bench = Bench::new();
    assert_eq!(colour_scheme(&bench), "sunny-glade");
    bench
        .window
        .global::<Preferences>()
        .invoke_set_colour_scheme(0);
    bench.settle();
    let chosen = colour_scheme(&bench);
    assert_ne!(chosen, "sunny-glade");
    start_again(&bench.folder, move |bench| {
        assert_eq!(colour_scheme(bench), chosen);
        let file = bench.folder.path().join("config/config.json");
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains(&chosen), "{text}");
        fs::write(&file, text.replace(&chosen, "from-the-future")).unwrap();
    });
    start_again(&bench.folder, |bench| {
        assert_eq!(colour_scheme(bench), "sunny-glade");
    });
}

#[test]
fn the_settings_are_kept() {
    let bench = Bench::new();
    bench.run(Command::Preferences);
    let page = bench.window.global::<Preferences>();
    page.invoke_set_theme(ThemeChoice::Dark);
    page.invoke_set_colour_scheme(3);
    page.invoke_set_clear_clipboard_after(30);
    page.invoke_set_lock_after_minutes(9);
    page.invoke_set_save_automatically(false);
    page.invoke_set_language(LanguageChoice::German);
    bench.settle();
    // The new language is there at once.
    assert!(bench.has("Einstellungen") && !bench.has("Settings"));
    assert!(bench.window.global::<Theme>().get_dark());
    start_again(&bench.folder, |bench| {
        assert!(bench.has("Lokale Datenbank laden"));
        assert!(bench.window.global::<Theme>().get_dark());
        bench.run(Command::Preferences);
        let page = bench.window.global::<Preferences>();
        assert_eq!(page.get_theme(), ThemeChoice::Dark);
        assert_eq!(bench.window.global::<Theme>().get_colour_scheme(), 3);
        assert_eq!(page.get_clear_clipboard_after(), 30);
        assert_eq!(page.get_lock_after_minutes(), 9);
        assert!(!page.get_save_automatically());
        assert_eq!(page.get_language(), LanguageChoice::German);
    });
}

#[test]
fn an_entry_is_dragged_into_a_group() {
    let (bench, file) = with_an_entry();
    bench.drag(&bench.row("One", LIST), "Shopping");
    sample::read(&file, |database| {
        assert_eq!(database.root.entries.len(), 0);
        assert_eq!(database.root.groups[0].entries.len(), 1);
    });
}
