//! One layout becomes the other while something is open (UI-01, UI-02): a
//! phone is turned, a window is dragged to another size. Nothing is lost.

use std::sync::Arc;

use keemesh_platform::testing::TestFolder;
use slint::{ComponentHandle, Model};

use super::{
    bench::{Bench, LIST, LONG, Setup, TREE, start_again},
    central::{create_central, state},
    compact::on_a_phone,
    fingers::{DESKTOP, PHONE, SMALLEST},
    fitting::with_text_sizes,
    sample,
};
use crate::generated::{
    Browser, Command, CompactMenu, DateOwner, DatePicker, Dialog, EntryEditor, LayoutChoice,
    MainWindow, Metrics, Page, Preferences, Shell,
};

fn is_compact(window: &MainWindow) -> bool {
    window.global::<Metrics>().get_compact()
}

#[test]
fn the_width_decides_about_the_layout() {
    let bench = Bench::new();
    assert!(!is_compact(&bench.window));
    for (width, is_narrow) in [(600, false), (599, true), (320, true), (600, false)] {
        bench.resize((width, 900));
        assert_eq!(is_compact(&bench.window), is_narrow, "{width}");
    }
    // A low window on a desk is still a wide one.
    bench.resize((900, 480));
    assert!(!is_compact(&bench.window));

    // A phone that is turned stays a phone. A tablet is none.
    let metrics = bench.window.global::<Metrics>();
    let in_the_hand = |width, height| metrics.invoke_is_narrow(width, height, true);
    assert!(in_the_hand(360.0, 780.0) && in_the_hand(780.0, 360.0));
    assert!(!in_the_hand(800.0, 1_280.0) && !in_the_hand(1_280.0, 800.0));
    // The window has no size before it is shown.
    assert!(!metrics.invoke_is_narrow(0.0, 0.0, false));
}

/// With larger texts the wide layout needs more room, so it begins later. Smaller
/// ones do not let it begin where it was not made for.
#[test]
fn the_size_of_the_texts_moves_the_border() {
    let bench = Bench::new();
    for (text_size, border) in [(-2, 600), (0, 600), (2, 680), (6, 840)] {
        bench.enlarge(text_size);
        for (width, is_narrow) in [(border, false), (border - 1, true)] {
            bench.resize((width, 900));
            assert_eq!(is_compact(&bench.window), is_narrow, "{text_size}, {width}");
        }
    }
    // Without a change of the window.
    bench.resize((700, 900));
    assert!(is_compact(&bench.window));
    bench.enlarge(0);
    assert!(!is_compact(&bench.window));
}

#[test]
fn a_program_can_start_narrow() {
    let bench = Bench::new();
    bench.resize(PHONE);
    assert!(is_compact(&bench.window));
    bench.create_database("Example");
    bench.resize(DESKTOP);
    bench.resize(PHONE);
    assert_eq!(bench.rows(TREE), ["Example"]);
}

/// The choice in the settings goes before the size (UI-02), except where the
/// wide layout has no room.
#[test]
fn the_user_can_choose_the_layout() {
    let bench = Bench::new();
    let metrics = bench.window.global::<Metrics>();
    let in_the_hand = |width, height| metrics.invoke_is_narrow(width, height, true);
    let choose = |layout| {
        let preferences = bench.window.global::<Preferences>();
        preferences.invoke_set_layout(layout);
        bench.settle();
        assert_eq!(preferences.get_layout(), layout);
    };
    bench.run(Command::Preferences);

    choose(LayoutChoice::Compact);
    assert!(is_compact(&bench.window));
    assert_eq!(bench.page(), Page::Preferences);
    assert!(in_the_hand(800.0, 1_280.0));

    choose(LayoutChoice::Wide);
    assert!(!is_compact(&bench.window));
    assert!(!in_the_hand(780.0, 360.0) && in_the_hand(360.0, 780.0));
    bench.resize(PHONE);
    assert!(is_compact(&bench.window));

    choose(LayoutChoice::Automatic);
    assert!(is_compact(&bench.window));
    bench.resize(DESKTOP);
    assert!(!is_compact(&bench.window));

    choose(LayoutChoice::Compact);
    start_again(&bench.folder, |bench| {
        assert!(is_compact(&bench.window));
    });
}

#[test]
fn the_selected_entry_stays_the_one_that_is_shown() {
    let bench = on_a_phone();
    bench.resize(DESKTOP);
    // Nothing is selected, so there is the list on both sides.
    assert_eq!(bench.page(), Page::Main);
    bench.select_in_tree("Bank");
    bench.toggle("Bank");
    bench.select("Account");
    bench.press("Show Password");
    assert!(bench.shows("Kv7-invented-Rw2"));
    bench.resize(PHONE);
    assert_eq!(
        (bench.page(), bench.title().as_str()),
        (Page::Entry, "Account")
    );
    // What was hidden stays hidden, and what was shown is hidden again.
    assert!(!bench.shows("Kv7-invented-Rw2"));
    assert_eq!(
        bench.window.global::<Browser>().get_tree().iter().count(),
        0
    );

    bench.resize(DESKTOP);
    assert_eq!(
        (bench.page(), bench.title().as_str()),
        (Page::Main, "Account")
    );
    assert_eq!(bench.marked(LIST).as_deref(), Some("Account"));
    assert_eq!(bench.marked(TREE).as_deref(), Some("Account"));

    // On the list of the phone it is only marked.
    bench.resize(PHONE);
    bench.go_back();
    assert_eq!(bench.marked(TREE).as_deref(), Some("Account"));
    bench.resize(DESKTOP);
    assert_eq!(bench.title(), "Account");
}

#[test]
fn what_is_in_the_editor_stays_there() {
    let bench = on_a_phone();
    bench.tap_row("Mail");
    bench.press("Edit entry");
    bench.enter("Title", "Letters");
    bench.enter("Password", "half-typed");
    let editor = bench.window.global::<EntryEditor>();
    editor.invoke_set_expires(true);
    bench.settle();
    bench.click_at(&bench.all("Expiry date")[0], 1);
    let picker = bench.window.global::<DatePicker>();
    assert_ne!(picker.get_owner(), DateOwner::None);
    for size in [DESKTOP, PHONE, DESKTOP] {
        bench.resize(size);
        assert_eq!(bench.page(), Page::EntryEditor);
        assert_eq!(bench.text_in("Title"), "Letters");
        assert_eq!(editor.get_password(), "half-typed");
        // It belonged to a field that is somewhere else now.
        assert_eq!(picker.get_owner(), DateOwner::None);
    }
    bench.resize(PHONE);
    bench.press("Save");
    assert_eq!(
        (bench.page(), bench.title().as_str()),
        (Page::Entry, "Letters")
    );
}

#[test]
fn an_open_history_stays_open() {
    let bench = on_a_phone();
    bench.tap_row("Mail");
    bench.press("Edit entry");
    bench.enter("Title", "Letters");
    bench.press("Save");
    bench.run(Command::History);
    bench.resize(DESKTOP);
    assert_eq!(bench.page(), Page::History);
    // The tree is beside it again.
    assert_eq!(bench.marked(TREE).as_deref(), Some("Letters"));
    bench.resize(PHONE);
    assert_eq!(bench.page(), Page::History);
    assert_eq!(bench.rows(TREE), Vec::<String>::new());
    bench.go_back();
    assert_eq!(
        (bench.page(), bench.title().as_str()),
        (Page::Entry, "Letters")
    );
}

#[test]
fn a_dialog_with_a_text_stays_open() {
    let bench = on_a_phone();
    bench.run(Command::NewGroup);
    bench.type_text("Half a");
    bench.resize(DESKTOP);
    let shell = bench.window.global::<Shell>();
    assert_eq!(shell.get_dialog(), Dialog::Group);
    // The keyboard is still in its field.
    bench.type_text(" group");
    bench.resize(PHONE);
    bench.press("Create");
    assert!(bench.rows(TREE).contains(&"Half a group".to_owned()));
}

#[test]
fn a_password_that_is_being_entered_stays() {
    let bench = on_a_phone();
    bench.run(Command::Lock);
    let (first, second) = sample::PASSWORD.split_at(5);
    bench.type_password("Master password", first);
    bench.resize(DESKTOP);
    bench.type_text(second);
    bench.resize(PHONE);
    bench.press("Unlock");
    assert_eq!(bench.page(), Page::Main);
}

#[test]
fn matches_stay_and_belong_to_the_search() {
    let bench = on_a_phone();
    bench.run(Command::Search);
    bench.type_text("card");
    bench.resize(DESKTOP);
    assert_eq!(bench.text_in("Search"), "card");
    assert_eq!(bench.rows(LIST), ["Credit card"]);
    bench.resize(PHONE);
    assert_eq!(bench.text_in("Search"), "card");
    assert_eq!(bench.rows(LIST), ["Credit card"]);
    // The way back from a filter that was chosen in the wide layout.
    bench.resize(DESKTOP);
    bench.press("Expired");
    bench.resize(PHONE);
    assert_eq!(bench.rows(LIST), ["Heating"]);
    assert!(bench.go_back());
    assert!(!bench.rows(TREE).is_empty());
    assert!(!bench.go_back());
}

#[test]
fn a_menu_does_not_stay_without_its_button() {
    let bench = on_a_phone();
    bench.press("Menu");
    assert_eq!(bench.menu(), CompactMenu::More);
    bench.resize(DESKTOP);
    assert_eq!(bench.menu(), CompactMenu::None);
    // The menu of the wide layout closes with its button as well.
    bench.press("Menu");
    bench.resize(PHONE);
    bench.tap_row("Mail");
    assert_eq!(
        (bench.page(), bench.title().as_str()),
        (Page::Entry, "Mail")
    );
}

#[test]
fn a_save_that_runs_ends_in_the_other_layout() {
    let bench = on_a_phone();
    bench.tap_row("Mail");
    bench.press("Edit entry");
    let editor = bench.window.global::<EntryEditor>();
    bench.enter("Title", "Letters");
    // Without waiting for the job.
    editor.invoke_save();
    assert!(bench.desk.borrow().is_busy());
    bench.stage.resize(bench.window.window(), DESKTOP, 1.0);
    bench.redraw();
    bench.settle();
    assert_eq!(
        (bench.page(), bench.title().as_str()),
        (Page::Main, "Letters")
    );
    let path = bench.folder.path().join("shelf/Example.kdbx");
    assert_eq!(sample::titles_in(&path), ["Letters"]);
    assert!(
        !bench
            .window
            .global::<Shell>()
            .get_tabs()
            .iter()
            .any(|tab| tab.unsaved)
    );
}

#[test]
fn every_database_takes_over_the_layout() {
    let bench = on_a_phone();
    bench.resize(DESKTOP);
    bench.select_in_tree("Bank");
    bench.select("Account");
    bench.run(Command::StartPage);
    bench.create_database("Travel");
    bench.resize(PHONE);
    assert_eq!(bench.rows(TREE), ["Travel"]);
    bench.press("Travel");
    bench.press("Example");
    assert_eq!(
        (bench.page(), bench.title().as_str()),
        (Page::Entry, "Account")
    );
    bench.wait(LONG);
    assert_eq!(bench.page(), Page::Unlock);
}

/// On the smallest screen, every button of the page with the settings of a
/// database stays within its card, and beside its text or below it.
///
/// With a wide font, a German button beside its text went beyond the edge of the
/// card.
fn the_database_page_fits(language: Option<&'static str>, text_size: i32) {
    let setup = Setup {
        language,
        ..Setup::default()
    };
    let bench = Bench::with(Arc::new(TestFolder::new()), setup);
    bench.create_database("Example");
    let central = bench.folder.path().join("Share.kdbx");
    create_central(&bench, &central);
    assert_eq!(state(&bench), "synced");
    bench.enlarge(text_size);
    // High enough for all rows.
    bench.resize((SMALLEST.0, 2_000));
    let ends = |name: &str| {
        let element = bench.all(name).pop().expect("it is on the page");
        let left = element.absolute_position().x;
        (left, left + element.size().width)
    };
    let is_below = |button: &str, text: &str| {
        let element = |name: &str| bench.all(name).pop().expect("it is on the page");
        let text = element(text);
        text.absolute_position().y + text.size().height <= element(button).absolute_position().y
    };
    // A note takes the whole width that a card has for its content.
    let note = "KeeMesh works with this file, also when nothing else can be reached.";
    let end_of_card = ends(note).1;
    for (text, button) in [
        ("Keep it in another place", "Change place…"),
        ("Choose another central KDBX file", "Choose file…"),
        ("Create a new central KDBX file", "Choose place…"),
        ("No longer sync", "Stop using it…"),
        ("", "Sync now"),
    ] {
        let (left, right) = ends(button);
        assert!(right <= end_of_card, "\"{button}\" ends at {right}");
        if !text.is_empty() {
            let is_apart = ends(text).1 <= left || is_below(button, text);
            assert!(is_apart, "\"{text}\" runs into \"{button}\"");
        }
    }
}

#[test]
fn the_database_page_fits_on_a_small_screen() {
    with_text_sizes(|text_size| the_database_page_fits(None, text_size));
}

#[test]
fn the_database_page_fits_on_a_small_screen_in_german() {
    with_text_sizes(|text_size| the_database_page_fits(Some("de_DE"), text_size));
}
