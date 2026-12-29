//! Custom icons in the editor of an entry and in the dialog of a group
//! (ICON-10 to ICON-14, ICON-21a, ICON-22, ICON-31).

use std::path::{Path, PathBuf};

use keemesh_core::{
    edit::{self, GroupProperties},
    icon,
    model::{Database, Time, Uuid, Value, field_name},
    secret::{SecretBytes, SharedText},
};
use slint::{ComponentHandle, Model, platform::Key};

use super::{
    bench::{Bench, LONG, fill, open_filled_on_shelf},
    sample,
    trouble::says_not_saved,
};
use crate::{
    generated::{Command, EntryEditor, IconPicker, Page, PictureState, Question},
    presenter::icon_choice::testing::picture,
};

pub(super) const RED: [u8; 3] = [200, 30, 30];
pub(super) const GREEN: [u8; 3] = [30, 160, 60];
pub(super) const BLUE: [u8; 3] = [40, 60, 200];

/// Adds an icon to a database as the program stores it.
pub(super) fn add_icon(database: &mut Database, name: &str, color: [u8; 3], now: Time) -> Uuid {
    let imported = icon::import(&picture(color)).unwrap();
    edit::add_icon(database, imported.file, name, now).unwrap()
}

/// Adds an entry with this icon to the topmost group.
pub(super) fn add_entry_with(
    database: &mut Database,
    title: &str,
    icon: Uuid,
    now: Time,
) -> keemesh_core::Result<Uuid> {
    let usual = sample::usual(title, "somebody", "", 0);
    let root = database.root.uuid;
    sample::entry(database, root, &usual, now, |version| {
        version.custom_icon = Value::Known(icon);
        Ok(())
    })
}

pub(super) fn add_group_with(
    database: &mut Database,
    name: &str,
    icon: Uuid,
    now: Time,
) -> keemesh_core::Result<Uuid> {
    let properties = GroupProperties {
        name: SharedText::copy_of(name)?,
        custom_icon: Some(icon),
        ..GroupProperties::default()
    };
    let root = database.root.uuid;
    edit::add_group(database, root, &properties, now)
}

/// The names of the icons in a file, in the order of the file.
pub(super) fn names_in(file: &Path) -> Vec<String> {
    sample::read(file, names_of)
}

fn names_of(database: &Database) -> Vec<String> {
    let icons = database.meta.custom_icons.iter().flat_map(|all| &all.icons);
    icons
        .map(|icon| icon.name.clone().unwrap_or_default().expose().to_owned())
        .collect()
}

/// The name of the icon that an entry of the topmost group has in a file.
/// `None`: a built-in one.
pub(super) fn icon_of(file: &Path, title: &str) -> Option<String> {
    sample::read(file, |database| {
        let mut entries = database.root.entries.iter();
        let entry = entries.find(|entry| entry.current.title() == title);
        let icon = entry.expect("the entry").current.custom_icon()?;
        let icon = database.meta.custom_icon(icon).expect("it is there");
        Some(icon.name.clone().unwrap_or_default().expose().to_owned())
    })
}

/// The icon that is marked in the list.
pub(super) fn chosen(bench: &Bench) -> Option<String> {
    let page = bench.window.global::<IconPicker>();
    let index = usize::try_from(page.get_own_current()).ok()?;
    Some(page.get_own().row_data(index)?.name.into())
}

/// The icons of the database that the list shows.
pub(super) fn listed(bench: &Bench) -> Vec<String> {
    let own = bench.window.global::<IconPicker>().get_own();
    own.iter().map(|icon| icon.name.into()).collect()
}

/// A program with a new entry that has no icon of its own yet.
pub(super) fn with_new_entry() -> (Bench, PathBuf) {
    let (bench, file) = open_filled_on_shelf(Vec::new(), |_, _| Ok(()));
    bench.press("New entry");
    bench.type_text("One");
    bench.select_tab("Icon");
    (bench, file)
}

/// A program with a database in which "Bank" is the icon of an entry "One" and
/// of a group. "Tax" is not used.
pub(super) fn with_icons() -> (Bench, PathBuf) {
    open_filled_on_shelf(Vec::new(), |database, now| {
        let bank = add_icon(database, "Bank", RED, now);
        add_icon(database, "Tax", GREEN, now);
        add_entry_with(database, "One", bank, now)?;
        add_group_with(database, "Money", bank, now)?;
        Ok(())
    })
}

pub(super) fn edit_icon_of_one(bench: &Bench) {
    bench.select("One");
    bench.press("Edit");
    bench.select_tab("Icon");
}

#[test]
fn new_pictures_are_saved_together_with_the_entry() {
    let (bench, file) = with_new_entry();
    bench.choose_next(&[("red.png", &picture(RED)), ("blue.png", &picture(BLUE))]);
    bench.press("Add picture…");
    assert_eq!(listed(&bench), ["blue", "red"]);
    // What was added last is chosen, and the editor shows it.
    assert_eq!(chosen(&bench).as_deref(), Some("blue"));
    let shown = bench.window.global::<EntryEditor>().get_icon();
    assert_eq!(shown.state, PictureState::Ready);
    assert!(names_in(&file).is_empty());

    bench.press("Save");
    assert_eq!(bench.page(), Page::Main);
    assert_eq!(names_in(&file), ["red", "blue"]);
    assert_eq!(icon_of(&file, "One").as_deref(), Some("blue"));
}

#[test]
fn a_new_picture_is_gone_with_the_editor() {
    let (bench, file) = with_new_entry();
    bench.choose_next(&[("red.png", &picture(RED))]);
    bench.press("Add picture…");
    bench.press("Cancel");
    assert_eq!(bench.question(), Question::LeaveEditor);
    bench.press_on_top("Discard");
    assert_eq!(bench.page(), Page::Main);
    assert!(names_in(&file).is_empty());
    assert!(sample::titles_in(&file).is_empty());
}

/// Like everything else that was entered (SEC-03).
#[test]
fn an_automatic_lock_saves_a_new_picture() {
    let (bench, file) = with_new_entry();
    bench.choose_next(&[("red.png", &picture(RED))]);
    bench.press("Add picture…");
    bench.wait(LONG);
    assert_eq!(bench.page(), Page::Unlock);
    assert_eq!(names_in(&file), ["red"]);
    assert_eq!(icon_of(&file, "One").as_deref(), Some("red"));
}

#[test]
fn files_that_are_no_pictures_are_named_and_the_others_are_taken() {
    let (bench, file) = with_new_entry();
    let large = vec![0; usize::try_from(icon::MAX_FILE_SIZE).unwrap() + 1];
    let mut broken = picture(GREEN);
    broken.truncate(broken.len() / 2);
    bench.choose_next(&[
        ("notes.txt", b"no picture"),
        ("red.png", &picture(RED)),
        ("large.png", &large),
        ("list.txt", b"no picture either"),
        ("broken.png", &broken),
    ]);
    bench.press("Add picture…");
    assert_eq!(listed(&bench), ["red"]);
    for text in [
        "Not added: notes.txt, list.txt. It is no picture in the format PNG or JPEG.",
        "Not added: large.png. The file is larger than 1 MB.",
        "Not added: broken.png. The file is not a valid picture.",
    ] {
        assert!(bench.has_text(text), "{text}: {:?}", bench.names());
    }
    bench.press("Save");
    assert_eq!(names_in(&file), ["red"]);
}

/// ICON-13
#[test]
fn a_picture_that_is_there_is_chosen_and_not_added_again() {
    let (bench, file) = with_icons();
    bench.press("New entry");
    bench.type_text("Two");
    bench.select_tab("Icon");
    bench.choose_next(&[
        ("office.png", &picture(GREEN)),
        ("blue.png", &picture(BLUE)),
        ("again.png", &picture(BLUE)),
        ("other.png", &picture(GREEN)),
    ]);
    bench.press("Add picture…");
    assert_eq!(listed(&bench), ["Bank", "blue", "Tax"]);
    assert_eq!(chosen(&bench).as_deref(), Some("Tax"));
    for (file, name) in [
        ("office.png", "Tax"),
        ("again.png", "blue"),
        ("other.png", "Tax"),
    ] {
        let text = fill("“{0}” is there already, as “{1}”.", &[file, name]);
        assert!(bench.has(&text), "{text}: {:?}", bench.names());
    }
    bench.press("Save");
    assert_eq!(names_in(&file), ["Bank", "Tax", "blue"]);
    assert_eq!(icon_of(&file, "Two").as_deref(), Some("Tax"));
}

#[test]
fn a_new_picture_is_taken_away_without_a_question() {
    let (bench, file) = with_icons();
    edit_icon_of_one(&bench);
    bench.choose_next(&[("blue.png", &picture(BLUE))]);
    bench.press("Add picture…");
    assert_eq!(chosen(&bench).as_deref(), Some("blue"));
    bench.press("Remove icon");
    assert_eq!(bench.question(), Question::None);
    assert_eq!(listed(&bench), ["Bank", "Tax"]);
    assert_eq!(chosen(&bench).as_deref(), Some("Bank"));
    // Nothing is left to be saved.
    bench.press("Cancel");
    assert_eq!(bench.page(), Page::Main);
    assert_eq!(names_in(&file), ["Bank", "Tax"]);
}

/// ICON-22: at once for the whole database, but the entry that is open keeps
/// what was entered.
#[test]
fn removing_an_icon_leaves_what_was_entered() {
    let (bench, file) = with_icons();
    bench.select("One");
    bench.press("Edit");
    bench.enter("Username", "somebody else");
    bench.select_tab("Icon");
    bench.press("Remove icon");
    assert_eq!(bench.question(), Question::RemoveIcons);
    assert!(bench.has("Remove the icon “Bank”?"));
    assert!(
        bench.has("In use: 1 entry, 1 group."),
        "{:?}",
        bench.names()
    );
    // Enter is no yes.
    bench.key(Key::Return);
    assert_eq!(bench.question(), Question::None);
    assert_eq!(names_in(&file), ["Bank", "Tax"]);

    bench.press("Remove icon");
    bench.press("Remove");
    assert_eq!(names_in(&file), ["Tax"]);
    assert_eq!(icon_of(&file, "One"), None);
    assert_eq!(bench.page(), Page::EntryEditor);
    assert_eq!(chosen(&bench), None);
    bench.select_tab("Entry");
    assert_eq!(bench.text_in("Username"), "somebody else");
    bench.press("Save");
    assert_eq!(icon_of(&file, "One"), None);
    sample::read(&file, |database| {
        let entry = &database.root.entries[0];
        assert_eq!(entry.current.text(field_name::USER_NAME), "somebody else");
        let icons = entry.versions().map(|version| version.custom_icon());
        assert!(icons.flatten().next().is_none());
    });
}

#[test]
fn another_icon_can_take_the_place_of_a_removed_one() {
    let (bench, file) = with_icons();
    edit_icon_of_one(&bench);
    bench.press("Remove icon");
    // The list of the editor below has the same names.
    bench.select_on_top("Tax");
    bench.press("Remove");
    assert_eq!(names_in(&file), ["Tax"]);
    assert_eq!(icon_of(&file, "One").as_deref(), Some("Tax"));
    assert_eq!(chosen(&bench).as_deref(), Some("Tax"));
    sample::read(&file, |database| {
        assert!(database.root.groups[0].custom_icon().is_some());
    });
    // The editor has nothing to save because of it.
    bench.press("Cancel");
    assert_eq!(bench.page(), Page::Main);
}

/// An entry that is not saved yet can have an icon that is removed.
#[test]
fn a_removed_icon_does_not_come_back_with_the_entry() {
    let (bench, file) = with_icons();
    edit_icon_of_one(&bench);
    bench.select("Tax");
    bench.press("Remove icon");
    assert!(bench.has("It is not used anywhere in the database."));
    bench.press("Remove");
    assert_eq!(chosen(&bench), None);
    bench.press("Save");
    assert_eq!(names_in(&file), ["Bank"]);
    assert_eq!(icon_of(&file, "One"), None);
}

/// ICON-31
#[test]
fn the_search_finds_names_in_both_lists() {
    let (bench, file) = with_icons();
    edit_icon_of_one(&bench);
    let built_in = || {
        bench
            .window
            .global::<IconPicker>()
            .get_built_in()
            .row_count()
    };
    assert_eq!(built_in(), 69);
    bench.enter("Search icons", "bank");
    assert_eq!(listed(&bench), ["Bank"]);
    // "Bank" and "Banknote"
    assert_eq!(built_in(), 2);
    bench.enter("Search icons", "banknote");
    assert!(listed(&bench).is_empty());
    bench.select("Banknote");
    bench.press("Save");
    assert_eq!(icon_of(&file, "One"), None);
    sample::read(&file, |database| {
        assert_eq!(database.root.entries[0].current.icon(), 66);
    });
    bench.press("Edit");
    bench.select_tab("Icon");
    bench.enter("Search icons", "there is no such name");
    assert!(bench.has("No icon has this name."));
}

#[test]
fn icons_are_chosen_with_the_keyboard() {
    let (bench, file) = with_icons();
    edit_icon_of_one(&bench);
    bench.click_at(&bench.all("Search icons")[0], 1);
    bench.key(Key::DownArrow);
    bench.key(Key::RightArrow);
    assert_eq!(chosen(&bench).as_deref(), Some("Tax"));
    bench.key(Key::LeftArrow);
    assert_eq!(chosen(&bench).as_deref(), Some("Bank"));
    bench.key(Key::Tab);
    bench.key(Key::Home);
    assert_eq!(chosen(&bench), None);
    bench.key(Key::RightArrow);
    bench.press("Save");
    sample::read(&file, |database| {
        assert_eq!(database.root.entries[0].current.icon(), 1);
    });
}

#[test]
fn a_group_gets_a_new_picture_in_its_dialog() {
    let (bench, file) = with_icons();
    bench.run(Command::NewGroup);
    bench.enter("Name", "Shopping");
    bench.choose_next(&[("blue.png", &picture(BLUE))]);
    bench.press("Add picture…");
    assert_eq!(chosen(&bench).as_deref(), Some("blue"));
    bench.press("Create");
    assert_eq!(names_in(&file), ["Bank", "Tax", "blue"]);
    let icon = |name: &str| {
        sample::read(&file, |database| {
            let mut groups = database.root.groups.iter();
            let group = groups.find(|group| group.name() == name).unwrap();
            let icon = database.meta.custom_icon(group.custom_icon()?)?;
            icon.name.as_ref().map(|name| name.expose().to_owned())
        })
    };
    assert_eq!(icon("Shopping").as_deref(), Some("blue"));

    // Removing it while the dialog is open leaves nothing that is unsaved.
    bench.run(Command::EditGroup);
    assert_eq!(chosen(&bench).as_deref(), Some("blue"));
    bench.press("Remove icon");
    bench.press("Remove");
    assert_eq!(names_in(&file), ["Bank", "Tax"]);
    bench.press_on_top("Cancel");
    assert_eq!(bench.question(), Question::None);
    assert_eq!(icon("Shopping"), None);
}

/// A dialog with a new picture asks like one with a new name.
#[test]
fn a_group_dialog_does_not_lose_a_picture_silently() {
    let (bench, file) = with_icons();
    bench.select("Money");
    bench.run(Command::EditGroup);
    bench.choose_next(&[("blue.png", &picture(BLUE))]);
    bench.press("Add picture…");
    bench.press_on_top("Cancel");
    assert_eq!(bench.question(), Question::LeaveGroupForm);
    bench.press_on_top("Save");
    assert_eq!(names_in(&file), ["Bank", "Tax", "blue"]);
}

/// Neither the picture nor the entry is lost, and nobody hears that they were
/// saved (DB-08).
#[test]
fn a_new_picture_that_cannot_be_written_is_not_called_saved() {
    let (bench, file) = with_new_entry();
    bench.choose_next(&[("red.png", &picture(RED))]);
    bench.press("Add picture…");
    let blocked = bench.block_folder("shelf");
    bench.press("Save");
    assert!(says_not_saved(&bench));
    assert!(names_in(&file).is_empty());
    drop(blocked);
    bench.press("Try again");
    assert!(!says_not_saved(&bench));
    assert_eq!(icon_of(&file, "One").as_deref(), Some("red"));
}

/// ICON-14: what cannot be shown is left as it is.
#[test]
fn a_picture_that_cannot_be_shown_stays_in_the_file() {
    let content = b"a format that nobody knows";
    let (bench, file) = open_filled_on_shelf(Vec::new(), |database, now| {
        let content = SecretBytes::from(content.to_vec());
        let icon = edit::add_icon(database, content, "Strange", now)?;
        add_entry_with(database, "One", icon, now)?;
        Ok(())
    });
    edit_icon_of_one(&bench);
    let shown = bench.window.global::<EntryEditor>().get_icon();
    assert_eq!(shown.state, PictureState::Unusable);
    bench.select_tab("Entry");
    bench.enter("Username", "somebody else");
    bench.press("Save");
    assert_eq!(icon_of(&file, "One").as_deref(), Some("Strange"));
    sample::read(&file, |database| {
        let icon = &database.meta.custom_icons.as_ref().unwrap().icons[0];
        assert_eq!(icon.data.known().unwrap().expose(), content);
    });
}

/// The pictures come after the user has closed the editor or opened another
/// one. They must not get into that one.
#[test]
fn pictures_go_to_the_editor_that_has_asked_for_them() {
    let (bench, _) = with_new_entry();
    bench.choose_next(&[("red.png", &picture(RED))]);
    let page = bench.window.global::<IconPicker>();
    page.invoke_add();
    bench.window.global::<EntryEditor>().invoke_cancel();
    bench.press_on_top("Discard");
    bench.press("New entry");
    bench.select_tab("Icon");
    bench.settle();
    assert!(listed(&bench).is_empty());
    assert_eq!(chosen(&bench), None);
}
