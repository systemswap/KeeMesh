//! The icons of a database in the settings (ICON-20 to ICON-25).

use std::path::PathBuf;

use i_slint_backend_testing::AccessibleRole;
use keemesh_core::{
    edit,
    model::{Database, field_name},
};
use slint::{ComponentHandle, Model, platform::Key};

use super::{
    bench::{Bench, LONG, open_filled_on_shelf, open_on_shelf},
    fingers::{DESKTOP, PHONE},
    fitting::with_text_sizes,
    icons::{BLUE, GREEN, RED, add_entry_with, add_group_with, add_icon, icon_of, names_in},
    sample,
    trouble::says_not_saved,
};
use crate::{
    generated::{
        Command, IconList, IconRemoval, IconRow, Page, PictureState, Preferences, Question,
    },
    presenter::icon_choice::testing::picture,
};

/// "Bank" is the icon of an entry and of a group, "Shop" that of an earlier
/// version, "Tax" and "Travel" are not used.
fn with_icons() -> (Bench, PathBuf) {
    open_filled_on_shelf(Vec::new(), |database, now| {
        let shop = add_icon(database, "Shop", BLUE, now);
        let bank = add_icon(database, "Bank", RED, now);
        add_icon(database, "Travel", [1, 2, 3], now);
        add_icon(database, "Tax", GREEN, now);
        let entry = add_entry_with(database, "One", shop, now)?;
        let mut version = database.entry(entry).unwrap().current.clone();
        version.custom_icon = keemesh_core::model::Value::Known(bank);
        edit::change_entry(database, entry, version, now)?;
        add_group_with(database, "Money", bank, now)?;
        Ok(())
    })
}

pub(super) fn open_list(bench: &Bench) {
    bench.run(Command::Preferences);
    bench.open_section("Icons");
    assert_eq!(bench.page(), Page::Preferences);
}

fn rows(bench: &Bench) -> Vec<IconRow> {
    bench
        .window
        .global::<IconList>()
        .get_rows()
        .iter()
        .collect()
}

fn listed(bench: &Bench) -> Vec<String> {
    rows(bench).into_iter().map(|row| row.name.into()).collect()
}

pub(super) fn selected(bench: &Bench) -> Vec<String> {
    let rows = rows(bench).into_iter().filter(|row| row.selected);
    rows.map(|row| row.name.into()).collect()
}

#[test]
fn the_list_shows_where_icons_are_used() {
    let (bench, _) = with_icons();
    open_list(&bench);
    let rows = rows(&bench);
    let uses = |row: &IconRow| (row.entries, row.groups, row.earlier_versions);
    let shown: Vec<_> = rows
        .iter()
        .map(|row| (row.name.as_str(), uses(row)))
        .collect();
    let expected = [
        ("Bank", (1, 1, 0)),
        ("Shop", (0, 0, 1)),
        ("Tax", (0, 0, 0)),
        ("Travel", (0, 0, 0)),
    ];
    assert_eq!(shown, expected);
    for row in &rows {
        assert_eq!(row.icon.state, PictureState::Ready);
        assert!(row.size.ends_with(" B"), "{}", row.size);
    }
    let describes = |name: &str| bench.all(name)[0].accessible_description();
    assert_eq!(describes("Bank").as_deref(), Some("1 entry, 1 group"));
    assert_eq!(describes("Shop").as_deref(), Some("1 earlier version"));
    assert_eq!(describes("Tax").as_deref(), Some("Not used"));

    bench.enter("Search icons", "a");
    assert_eq!(listed(&bench), ["Bank", "Tax", "Travel"]);
    bench.enter("Search icons", "x");
    assert_eq!(listed(&bench), ["Tax"]);
}

#[test]
fn pictures_are_added_and_selected() {
    let (bench, file) = with_icons();
    open_list(&bench);
    bench.enter("Search icons", "bank");
    bench.choose_next(&[
        ("office.png", &picture([9, 9, 9])),
        ("again.png", &picture(GREEN)),
        ("notes.txt", b"no picture"),
    ]);
    bench.press("Add pictures…");
    assert_eq!(names_in(&file), ["Shop", "Bank", "Travel", "Tax", "office"]);
    assert_eq!(selected(&bench), ["office", "Tax"]);
    assert!(bench.has("“again.png” is there already, as “Tax”."));
    assert!(bench.has_text("Not added: notes.txt."));
    // It is said once, not for ever.
    bench.press("Done");
    open_list(&bench);
    assert!(!bench.has_text("Not added: notes.txt."));
}

#[test]
fn an_icon_gets_another_name() {
    let (bench, file) = with_icons();
    open_list(&bench);
    bench.select("Bank");
    bench.press("Rename…");
    assert_eq!(bench.text_in("Name"), "Bank");
    bench.enter("Name", &"x".repeat(65));
    bench.press("Rename");
    assert!(bench.has("A name has at most 64 characters and no line breaks."));
    bench.enter("Name", " ");
    bench.press("Rename");
    assert!(bench.has("Enter a name."));
    bench.enter("Name", "Zebra");
    bench.press("Rename");
    assert_eq!(listed(&bench), ["Shop", "Tax", "Travel", "Zebra"]);
    assert_eq!(selected(&bench), ["Zebra"]);
    assert_eq!(names_in(&file), ["Shop", "Zebra", "Travel", "Tax"]);
    assert_eq!(icon_of(&file, "One").as_deref(), Some("Zebra"));

    // With the keyboard, which is in the list again.
    bench.key(Key::Home);
    bench.key(Key::F2);
    bench.key(Key::End);
    bench.type_text("s");
    bench.key(Key::Escape);
    assert_eq!(bench.question(), Question::LeaveIconName);
    bench.key(Key::Return);
    assert_eq!(names_in(&file), ["Shops", "Zebra", "Travel", "Tax"]);
}

/// SEC-03
#[test]
fn an_automatic_lock_saves_a_new_name() {
    let (bench, file) = with_icons();
    open_list(&bench);
    bench.select("Bank");
    bench.press("Rename…");
    bench.enter("Name", "Money");
    bench.wait(LONG);
    assert_eq!(names_in(&file), ["Shop", "Money", "Travel", "Tax"]);
    assert!(rows(&bench).is_empty());
    assert!(bench.has_text("“Example” is locked."));
}

#[test]
fn an_icon_gets_another_picture() {
    let (bench, file) = with_icons();
    open_list(&bench);
    bench.select("Bank");
    let content = |file: &PathBuf| {
        sample::read(file, |database: &Database| {
            let icon = &database.meta.custom_icons.as_ref().unwrap().icons[1];
            icon.data.known().unwrap().expose().to_vec()
        })
    };
    let before = content(&file);
    bench.choose_next(&[("new.png", &picture([9, 9, 9]))]);
    bench.press("Replace icon…");
    // An entry and a group show it, so nothing happens before the answer.
    assert_eq!(bench.question(), Question::ReplaceIcon);
    assert!(bench.has("Replace the icon “Bank”?"));
    assert!(bench.has("In use: 1 entry, 1 group. The new picture is shown there at once."));
    assert_eq!(content(&file), before);
    bench.press("Replace");
    let after = content(&file);
    assert_ne!(before, after);
    assert_eq!(names_in(&file), ["Shop", "Bank", "Travel", "Tax"]);
    assert_eq!(icon_of(&file, "One").as_deref(), Some("Bank"));
    // A file that is no picture changes nothing.
    bench.choose_next(&[("notes.txt", b"no picture")]);
    bench.press("Replace icon…");
    assert!(bench.has_text("Not added: notes.txt."));
    assert_eq!(content(&file), after);
}

#[test]
fn several_icons_are_removed_at_once() {
    let (bench, file) = with_icons();
    open_list(&bench);
    bench.click_at(&bench.all("Bank")[0], 1);
    bench.key_with(Key::Shift, Key::DownArrow);
    assert_eq!(selected(&bench), ["Bank", "Shop"]);
    bench.key(Key::Delete);
    assert_eq!(bench.question(), Question::RemoveIcons);
    assert!(bench.has("Remove 2 icons?"));
    let uses = "In use: 1 entry, 1 group, 1 earlier version.";
    assert!(bench.has(uses), "{:?}", bench.names());
    bench.select_on_top("Travel");
    bench.press("Remove");
    assert_eq!(names_in(&file), ["Travel", "Tax"]);
    assert_eq!(icon_of(&file, "One").as_deref(), Some("Travel"));
    assert!(selected(&bench).is_empty());
    assert_eq!(rows(&bench)[1].earlier_versions, 1);
}

/// With many icons there is a search for the one that takes the place. What was
/// chosen before stays in sight.
#[test]
fn a_replacement_is_found_by_its_name() {
    let (bench, file) = open_filled_on_shelf(Vec::new(), |database, now| {
        for shade in 0..13 {
            let name = format!("Shade {shade:02}");
            let icon = add_icon(database, &name, [shade; 3], now);
            if shade == 0 {
                add_entry_with(database, "One", icon, now)?;
            }
        }
        Ok(())
    });
    open_list(&bench);
    bench.select("Shade 00");
    bench.press("Remove…");
    let offered = || {
        let icons = bench.window.global::<IconRemoval>().get_replacements();
        let names: Vec<String> = icons.iter().map(|icon| icon.name.into()).collect();
        names
    };
    let search = |text: &str| {
        bench
            .window
            .global::<IconRemoval>()
            .invoke_find(text.into());
        bench.settle();
    };
    assert_eq!(offered().len(), 13);
    search("07");
    assert_eq!(offered(), ["", "Shade 07"]);
    bench.select_on_top("Shade 07");
    search("1");
    let found = [
        "", "Shade 01", "Shade 07", "Shade 10", "Shade 11", "Shade 12",
    ];
    assert_eq!(offered(), found);
    bench.press("Remove");
    assert_eq!(icon_of(&file, "One").as_deref(), Some("Shade 07"));
}

/// Nobody should remove an icon that they do not see.
#[test]
fn what_the_search_hides_is_not_selected() {
    let (bench, file) = with_icons();
    open_list(&bench);
    bench.click_at(&bench.all("Bank")[0], 1);
    bench.control_key('a');
    assert_eq!(selected(&bench).len(), 4);
    bench.enter("Search icons", "tax");
    bench.enter("Search icons", "");
    assert_eq!(selected(&bench), ["Tax"]);
    bench.press("Remove…");
    bench.press("Remove");
    assert_eq!(names_in(&file), ["Shop", "Bank", "Travel"]);
}

/// ICON-23
#[test]
fn icons_that_nothing_uses_are_removed_after_a_question() {
    let (bench, file) = with_icons();
    // The editor has chosen one, but the entry is not saved yet.
    bench.select("One");
    bench.press("Edit");
    bench.select_tab("Icon");
    bench.select("Tax");
    open_list(&bench);
    bench.press("Remove 1 unused…");
    assert_eq!(bench.question(), Question::RemoveUnusedIcons);
    assert!(bench.has("1 icon is removed from the database. This cannot be undone."));
    bench.press("Back");
    assert_eq!(names_in(&file).len(), 4);
    bench.press("Remove 1 unused…");
    bench.press("Remove");
    assert_eq!(names_in(&file), ["Shop", "Bank", "Tax"]);
    assert!(!bench.has_text("unused…"));
    bench.press("Done");
    assert_eq!(bench.page(), Page::EntryEditor);
    bench.press("Save");
    assert_eq!(icon_of(&file, "One").as_deref(), Some("Tax"));
}

/// An icon that an editor has chosen is removed here. What was entered in the
/// editor stays, without the icon.
#[test]
fn an_open_editor_learns_that_its_icon_is_gone() {
    let (bench, file) = with_icons();
    bench.select("One");
    bench.press("Edit");
    bench.enter("Username", "somebody else");
    bench.select_tab("Icon");
    bench.select("Tax");
    open_list(&bench);
    bench.select("Tax");
    bench.press("Remove…");
    bench.press("Remove");
    bench.press("Done");
    bench.press("Save");
    assert_eq!(icon_of(&file, "One"), None);
    sample::read(&file, |database| {
        assert_eq!(
            database.root.entries[0].current.text(field_name::USER_NAME),
            "somebody else"
        );
    });
}

/// The settings stay open. The keyboard goes from the search, which is gone, to
/// the page.
#[test]
fn a_lock_leaves_the_settings_usable() {
    let (bench, _) = with_icons();
    open_list(&bench);
    bench.control_key('f');
    bench.type_text("ta");
    assert_eq!(listed(&bench), ["Tax"]);
    bench.wait(LONG);
    assert_eq!(bench.page(), Page::Preferences);
    assert!(bench.has_text("“Example” is locked."));
    bench.key(Key::Escape);
    assert_eq!(bench.page(), Page::Unlock);
    bench.unlock();
    open_list(&bench);
    assert_eq!(listed(&bench).len(), 4);
}

#[test]
fn the_user_chooses_the_database() {
    let (bench, file) = with_icons();
    let other = file.with_file_name("Other.kdbx");
    sample::create(&other, "Other", |database, now| {
        add_icon(database, "Boat", RED, now);
        Ok(())
    });
    bench.desk.borrow_mut().open_at_start(other.clone());
    bench.settle();
    bench.unlock();
    // The settings begin with the database that was shown.
    open_list(&bench);
    assert_eq!(listed(&bench), ["Boat"]);
    let page = bench.window.global::<IconList>();
    assert_eq!(page.get_databases().row_count(), 2);
    bench.select("Boat");
    page.invoke_choose_database(0);
    bench.settle();
    assert_eq!(listed(&bench), ["Bank", "Shop", "Tax", "Travel"]);
    assert!(selected(&bench).is_empty());
    bench.choose_next(&[("new.png", &picture([9, 9, 9]))]);
    bench.press("Add pictures…");
    assert_eq!(names_in(&file).len(), 5);
    assert_eq!(names_in(&other), ["Boat"]);
}

#[test]
fn without_an_open_database_there_is_a_hint() {
    let bench = Bench::new();
    open_list(&bench);
    assert!(bench.has_text("Open one to see its icons here."));
    assert!(!bench.has("Add pictures…"));
    bench.key(Key::Escape);
    assert_eq!(bench.page(), Page::Start);

    let started = std::thread::spawn(|| {
        let (bench, _) = open_on_shelf(Vec::new());
        bench.run(Command::Lock);
        open_list(&bench);
        assert!(bench.has_text("“Example” is locked."));
        assert!(!bench.has("Add pictures…"));
    });
    started.join().unwrap();
}

/// The settings lie above the database, so they say what its page would say.
#[test]
fn a_change_that_cannot_be_written_is_said_here_as_well() {
    let (bench, file) = with_icons();
    open_list(&bench);
    let blocked = bench.block_folder("shelf");
    bench.select("Tax");
    bench.press("Remove…");
    bench.press("Remove");
    assert!(says_not_saved(&bench));
    assert_eq!(names_in(&file).len(), 4);
    drop(blocked);
    bench.press("Try again");
    assert!(!says_not_saved(&bench));
    assert_eq!(names_in(&file).len(), 3);
}

/// DB-08a
#[test]
fn without_automatic_saving_the_user_saves_the_icons() {
    let (bench, file) = with_icons();
    let preferences = bench.window.global::<Preferences>();
    preferences.invoke_set_save_automatically(false);
    open_list(&bench);
    assert!(!bench.has("Save"));
    bench.select("Tax");
    bench.press("Remove…");
    bench.press("Remove");
    assert_eq!(names_in(&file).len(), 4);
    bench.press("Save");
    assert_eq!(names_in(&file).len(), 3);
    assert!(!bench.has("Save"));
    // The keyboard does the same (UI-13).
    bench.select("Shop");
    bench.press("Remove…");
    bench.press("Remove");
    assert_eq!(names_in(&file).len(), 3);
    bench.control_key('s');
    assert_eq!(names_in(&file).len(), 2);
    assert!(!bench.has("Save"));
}

/// UI-05a
#[test]
fn the_buttons_stand_above_the_list_with_the_same_gaps() {
    with_text_sizes(|text_size| {
        let (bench, _) = with_icons();
        open_list(&bench);
        bench.enlarge(text_size);
        for size in [DESKTOP, PHONE] {
            bench.resize(size);
            bench.redraw();
            let names = ["Rename…", "Replace icon…", "Remove…", "Remove 2 unused…"];
            let places = names.map(|name| {
                let button = &bench.all(name)[0];
                (button.absolute_position(), button.size())
            });
            let list = bench.with_role(AccessibleRole::List)[0].absolute_position();
            for (place, size) in places {
                assert!(place.y + size.height <= list.y, "{text_size}, {places:?}");
            }
            // Those in one line follow each other at the same distance, and a line begins at
            // the left edge.
            for pair in places.windows(2) {
                let ((left, size), (right, _)) = (pair[0], pair[1]);
                if left.y == right.y {
                    let gap = right.x - left.x - size.width;
                    assert!((gap - 4.0).abs() < 0.6, "{text_size}, {places:?}");
                } else {
                    assert!(right.y >= left.y + size.height, "{text_size}, {places:?}");
                    assert_eq!(right.x, places[0].0.x, "{text_size}, {places:?}");
                }
            }
            let has_one_line = places[3].0.y == places[0].0.y;
            assert_eq!(has_one_line, size == DESKTOP, "{text_size}, {places:?}");
        }
    });
}

#[test]
fn without_icons_there_are_no_buttons_for_them() {
    let (bench, _) = open_on_shelf(Vec::new());
    open_list(&bench);
    assert!(bench.has("Add pictures…"));
    assert!(!bench.has("Rename…") && !bench.has("Replace icon…") && !bench.has("Remove…"));
}

/// UI-13
#[test]
fn the_keyboard_finds_an_icon() {
    let (bench, _) = with_icons();
    open_list(&bench);
    bench.control_key('f');
    bench.type_text("tr");
    assert_eq!(listed(&bench), ["Travel"]);
    // From the field down into the list.
    bench.key(Key::DownArrow);
    bench.key(Key::DownArrow);
    assert_eq!(selected(&bench), ["Travel"]);
}

/// The pictures were chosen, but the database is locked before they were read.
#[test]
fn pictures_for_a_locked_database_are_not_lost_silently() {
    let (bench, file) = with_icons();
    open_list(&bench);
    bench.choose_next(&[("new.png", &picture([9, 9, 9]))]);
    bench.window.global::<IconList>().invoke_add();
    bench.pass(LONG);
    bench.settle();
    assert_eq!(names_in(&file).len(), 4);
    let text = "The database was locked before the chosen files were read.";
    assert!(bench.has_text(text), "{:?}", bench.names());
}
