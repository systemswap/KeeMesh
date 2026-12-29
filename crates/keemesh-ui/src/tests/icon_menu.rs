//! The menu of a custom icon in the forms and in the settings (ICON-21,
//! ICON-21a, ICON-21b).

use std::path::Path;

use i_slint_backend_testing::ElementHandle;
use keemesh_core::{icon, model::Time};
use slint::{
    ComponentHandle, Model,
    platform::{Key, PointerEventButton, WindowEvent},
};

use super::{
    bench::{Bench, LONG, open_to_look_at},
    fingers::{PHONE, middle},
    icon_list::{open_list, selected},
    icons::{
        BLUE, GREEN, RED, chosen, edit_icon_of_one, icon_of, listed, names_in, with_icons,
        with_new_entry,
    },
    sample,
};
use crate::{
    generated::{
        Command, CompactMenu, Dialog, EntryEditor, IconMenu, IconPicker, ObjectIcon, Page,
        Question, Shell,
    },
    presenter::icon_choice::testing::picture,
};

/// An icon in the list of a form.
const CELL: &str = "IconCell";
/// An icon in the settings.
const ROW: &str = "IconRowView";

impl Bench {
    /// Presses the right button of the mouse in the middle of an element.
    fn right_click(&self, element: &ElementHandle) {
        let (position, button) = (middle(element), PointerEventButton::Right);
        self.send(WindowEvent::PointerMoved { position });
        self.send(WindowEvent::PointerPressed { position, button });
        self.send(WindowEvent::PointerReleased { position, button });
        self.settle();
    }

    /// The rows of the menu, and whether each one can be chosen.
    fn icon_commands(&self) -> Vec<(Command, bool)> {
        let entries = self.window.global::<IconMenu>().get_entries();
        let rows = entries.iter();
        rows.map(|entry| (entry.command, !entry.disabled)).collect()
    }

    /// Takes a row of the open menu with the keyboard. Rows that are disabled
    /// do not count.
    pub(super) fn take_row(&self, number: usize) {
        for _ in 0..number {
            self.key(Key::DownArrow);
        }
        self.key(Key::Return);
    }

    fn is_naming(&self) -> bool {
        self.has("Rename icon")
    }
}

/// An icon of the database in the list of a form. A built-in one can have the
/// same name; those come below.
fn own_cell(bench: &Bench, name: &str) -> ElementHandle {
    let mut cells = ElementHandle::find_by_element_type_name(&bench.window, CELL);
    let own = cells.find(|cell| cell.accessible_label().is_some_and(|label| label == name));
    own.expect("the icon")
}

/// The colour of a picture of one colour.
fn color(icon: &ObjectIcon) -> [u8; 3] {
    let pixels = icon.picture.to_rgba8().expect("a picture");
    let pixel = pixels.as_slice()[0];
    [pixel.r, pixel.g, pixel.b]
}

/// The picture of an icon in a file.
fn color_in(file: &Path, name: &str) -> [u8; 3] {
    let content = sample::read(file, |database| {
        let mut icons = database.meta.custom_icons.iter().flat_map(|all| &all.icons);
        let icon = icons.find(|icon| icon.name.as_ref().is_some_and(|text| text.expose() == name));
        let data = icon.expect("the icon").data.known();
        data.unwrap().expose().to_vec()
    });
    let known = [RED, GREEN, BLUE];
    let stored = |color| icon::import(&picture(color)).unwrap().file;
    let found = known
        .into_iter()
        .find(|color| stored(*color).expose() == content);
    found.expect("one of the pictures")
}

/// When the entry "One" was changed, and how many earlier versions it has.
fn state_of_one(file: &Path) -> (Option<Time>, usize) {
    sample::read(file, |database| {
        let mut entries = database.root.entries.iter();
        let entry = entries.find(|entry| entry.current.title() == "One");
        let entry = entry.unwrap();
        let times = entry.current.times.as_ref().unwrap();
        let changed = times.last_modified.known().copied();
        (
            changed,
            entry.history.iter().flat_map(|all| &all.versions).count(),
        )
    })
}

/// Opening the menu is no choice: the entry would be changed by it.
#[test]
fn the_menu_in_the_editor_is_about_the_icon_below_the_mouse() {
    let (bench, file) = with_icons();
    edit_icon_of_one(&bench);
    bench.choose_next(&[("blue.png", &picture(BLUE))]);
    bench.right_click(&own_cell(&bench, "Tax"));
    let both = [(Command::ReplaceIcon, true), (Command::RenameIcon, true)];
    assert_eq!(bench.icon_commands(), both);
    assert_eq!(chosen(&bench).as_deref(), Some("Bank"));
    bench.take_row(1);
    // Nothing uses it, so there is nothing to ask.
    assert_eq!(bench.question(), Question::None);
    assert_eq!(color_in(&file, "Tax"), BLUE);
    assert_eq!(color_in(&file, "Bank"), RED);
    assert_eq!(chosen(&bench).as_deref(), Some("Bank"));

    bench.right_click(&own_cell(&bench, "Tax"));
    bench.take_row(2);
    assert_eq!(bench.text_in("Name"), "Tax");
    bench.enter("Name", "Duty");
    bench.press("Rename");
    assert_eq!(names_in(&file), ["Bank", "Duty"]);
    assert_eq!(listed(&bench), ["Bank", "Duty"]);
    // The editor has nothing that is not saved.
    bench.press("Cancel");
    assert_eq!(bench.question(), Question::None);
    assert_eq!(bench.page(), Page::Main);
}

/// Everything that has the icon shows the new picture, and none of it is
/// changed.
#[test]
fn an_icon_in_use_is_replaced_after_a_question() {
    let (bench, file) = with_icons();
    let before = state_of_one(&file);
    edit_icon_of_one(&bench);
    bench.select_tab("Entry");
    bench.enter("Title", "One and a half");
    bench.select_tab("Icon");
    let replace = || {
        bench.choose_next(&[("blue.png", &picture(BLUE))]);
        bench.right_click(&own_cell(&bench, "Bank"));
        bench.take_row(1);
        assert_eq!(bench.question(), Question::ReplaceIcon);
        assert!(bench.has("Replace the icon “Bank”?"));
        let uses = "In use: 1 entry, 1 group. The new picture is shown there at once.";
        assert!(bench.has(uses), "{:?}", bench.names());
    };
    replace();
    bench.press("Back");
    assert_eq!(color_in(&file, "Bank"), RED);

    replace();
    bench.press("Replace");
    assert_eq!(bench.question(), Question::None);
    assert_eq!(color_in(&file, "Bank"), BLUE);
    assert_eq!(icon_of(&file, "One").as_deref(), Some("Bank"));
    assert_eq!(state_of_one(&file), before);
    // What is entered stays, and the editor shows the new picture.
    assert_eq!(bench.page(), Page::EntryEditor);
    assert_eq!(chosen(&bench).as_deref(), Some("Bank"));
    let editor = bench.window.global::<EntryEditor>();
    assert_eq!(color(&editor.get_icon()), BLUE);
    bench.press("Save");
    assert_eq!(icon_of(&file, "One and a half").as_deref(), Some("Bank"));
}

/// An icon that only the form has is changed in the form.
#[test]
fn a_new_icon_is_changed_in_the_draft() {
    let (bench, file) = with_new_entry();
    bench.choose_next(&[("red.png", &picture(RED))]);
    bench.press("Add picture…");
    bench.choose_next(&[("blue.png", &picture(BLUE))]);
    bench.right_click(&own_cell(&bench, "red"));
    bench.take_row(1);
    assert_eq!(bench.question(), Question::None);
    assert_eq!(listed(&bench), ["red"]);
    assert_eq!(chosen(&bench).as_deref(), Some("red"));
    let shown = bench.window.global::<IconPicker>().get_own();
    assert_eq!(color(&shown.row_data(0).unwrap().icon), BLUE);
    let editor = bench.window.global::<EntryEditor>();
    assert_eq!(color(&editor.get_icon()), BLUE);

    bench.right_click(&own_cell(&bench, "red"));
    bench.take_row(2);
    // The same rules as for an icon of the database.
    bench.enter("Name", &"x".repeat(65));
    bench.press("Rename");
    assert!(bench.has("A name has at most 64 characters and no line breaks."));
    bench.enter("Name", "Shop");
    bench.press("Rename");
    assert!(!bench.is_naming());
    assert_eq!(listed(&bench), ["Shop"]);
    assert!(names_in(&file).is_empty());

    bench.press("Save");
    assert_eq!(names_in(&file), ["Shop"]);
    assert_eq!(color_in(&file, "Shop"), BLUE);
    assert_eq!(icon_of(&file, "One").as_deref(), Some("Shop"));
}

/// SEC-03
#[test]
fn an_automatic_lock_saves_the_new_name_of_a_new_icon() {
    let (bench, file) = with_new_entry();
    bench.choose_next(&[("red.png", &picture(RED))]);
    bench.press("Add picture…");
    bench.right_click(&own_cell(&bench, "red"));
    bench.take_row(2);
    bench.enter("Name", "Shop");
    bench.wait(LONG);
    assert_eq!(bench.page(), Page::Unlock);
    assert_eq!(names_in(&file), ["Shop"]);
    assert_eq!(icon_of(&file, "One").as_deref(), Some("Shop"));
}

/// A picture that waits for an answer is not used after a lock.
#[test]
fn a_lock_takes_the_question_away() {
    let (bench, file) = with_icons();
    edit_icon_of_one(&bench);
    bench.choose_next(&[("blue.png", &picture(BLUE))]);
    bench.right_click(&own_cell(&bench, "Bank"));
    bench.take_row(1);
    assert_eq!(bench.question(), Question::ReplaceIcon);
    bench.wait(LONG);
    assert_eq!(bench.page(), Page::Unlock);
    assert_eq!(bench.question(), Question::None);
    assert_eq!(color_in(&file, "Bank"), RED);
}

/// The dialog of a group stays below the one for the name.
#[test]
fn renaming_keeps_what_is_entered_for_a_group() {
    let (bench, file) = with_icons();
    let dialog = || bench.window.global::<Shell>().get_dialog();
    bench.run(Command::NewGroup);
    bench.enter("Name", "Shopping");
    bench.right_click(&own_cell(&bench, "Tax"));
    bench.take_row(2);
    assert!(bench.is_naming());
    bench.type_text("Duty");
    // A step back asks about the name only, and the next one is for the group.
    bench.key(Key::Escape);
    assert_eq!(bench.question(), Question::LeaveIconName);
    bench.press_on_top("Discard");
    assert!(!bench.is_naming());
    assert_eq!(dialog(), Dialog::Group);
    assert_eq!(names_in(&file), ["Bank", "Tax"]);

    bench.right_click(&own_cell(&bench, "Tax"));
    bench.take_row(2);
    bench.type_text("Duty");
    bench.key(Key::Return);
    assert_eq!(names_in(&file), ["Bank", "Duty"]);
    assert_eq!(dialog(), Dialog::Group);
    bench.press("Create");
    assert_eq!(dialog(), Dialog::None);
    let groups = sample::read(&file, |database| {
        let groups = database.root.groups.iter();
        groups
            .map(|group| group.name().to_owned())
            .collect::<Vec<_>>()
    });
    assert!(groups.contains(&"Shopping".to_owned()), "{groups:?}");
}

#[test]
fn the_menu_opens_with_the_keyboard() {
    let (bench, _) = with_icons();
    edit_icon_of_one(&bench);
    bench.click_at(&bench.all("Search icons")[0], 1);
    bench.key(Key::DownArrow);
    bench.key(Key::RightArrow);
    assert_eq!(chosen(&bench).as_deref(), Some("Tax"));
    bench.key(Key::Menu);
    bench.take_row(2);
    assert_eq!(bench.text_in("Name"), "Tax");
    bench.key(Key::Escape);
    assert!(!bench.is_naming());
    bench.press("Cancel");
    bench.press_on_top("Discard");

    open_list(&bench);
    bench.click_at(&bench.row("Bank", ROW), 1);
    bench.key_with(Key::Shift, Key::F10);
    bench.take_row(2);
    assert_eq!(bench.text_in("Name"), "Bank");
}

/// The menu in the settings is about what is selected.
#[test]
fn the_menu_in_the_settings_keeps_several_icons_selected() {
    let (bench, _) = with_icons();
    open_list(&bench);
    bench.click_at(&bench.row("Bank", ROW), 1);
    bench.key_with(Key::Shift, Key::DownArrow);
    assert_eq!(selected(&bench), ["Bank", "Tax"]);
    bench.right_click(&bench.row("Tax", ROW));
    assert_eq!(selected(&bench), ["Bank", "Tax"]);
    let several = [
        (Command::ReplaceIcon, false),
        (Command::RenameIcon, false),
        (Command::RemoveIcon, true),
    ];
    assert_eq!(bench.icon_commands(), several);
    bench.take_row(1);
    assert_eq!(bench.question(), Question::RemoveIcons);
    assert!(bench.has("Remove 2 icons?"));
    bench.press_on_top("Back");

    // A row that is not selected becomes the only one.
    bench.click_at(&bench.row("Bank", ROW), 1);
    bench.right_click(&bench.row("Tax", ROW));
    assert_eq!(selected(&bench), ["Tax"]);
    assert!(bench.icon_commands().iter().all(|(_, enabled)| *enabled));
    bench.take_row(2);
    assert_eq!(bench.text_in("Name"), "Tax");
}

#[test]
fn a_finger_that_rests_opens_the_menu() {
    let (bench, file) = with_icons();
    edit_icon_of_one(&bench);
    bench.resize(PHONE);
    bench.hold(&own_cell(&bench, "Tax"));
    assert_eq!(bench.menu(), CompactMenu::Icon);
    assert_eq!(chosen(&bench).as_deref(), Some("Bank"));
    bench.key(Key::Back);
    assert_eq!(bench.menu(), CompactMenu::None);
    assert_eq!(bench.page(), Page::EntryEditor);

    bench.hold(&own_cell(&bench, "Tax"));
    bench.press_on_top("Rename…");
    assert_eq!(bench.menu(), CompactMenu::None);
    bench.enter("Name", "Duty");
    bench.press("Rename");
    assert_eq!(names_in(&file), ["Bank", "Duty"]);
    // A short touch chooses.
    bench.tap(&own_cell(&bench, "Duty"));
    assert_eq!(chosen(&bench).as_deref(), Some("Duty"));

    // The icons of the program cannot be changed.
    let built_in = built_in_cell(&bench);
    bench.hold(&built_in);
    assert_eq!(bench.menu(), CompactMenu::None);
    bench.tap(&built_in_cell(&bench));
    assert_eq!(chosen(&bench), None);
}

/// The menu and the dialog for the name lie above the dialog of a group, and a
/// step back closes only the one on top.
#[test]
fn on_a_phone_the_menu_lies_above_the_dialog_of_a_group() {
    let (bench, _) = with_icons();
    let dialog = || bench.window.global::<Shell>().get_dialog();
    bench.resize(PHONE);
    bench.run(Command::NewGroup);
    bench.hold(&own_cell(&bench, "Tax"));
    assert_eq!(bench.menu(), CompactMenu::Icon);
    assert!(bench.go_back());
    assert_eq!((bench.menu(), dialog()), (CompactMenu::None, Dialog::Group));

    bench.hold(&own_cell(&bench, "Tax"));
    let row = bench.all("Rename…").pop().expect("a row of the menu");
    bench.tap(&row);
    assert_eq!(bench.menu(), CompactMenu::None);
    assert!(bench.is_naming());
    assert!(bench.go_back());
    assert!(!bench.is_naming());
    assert_eq!(dialog(), Dialog::Group);
}

/// A built-in icon that can be touched.
fn built_in_cell(bench: &Bench) -> ElementHandle {
    let own = listed(bench);
    let cells = ElementHandle::find_by_element_type_name(&bench.window, CELL);
    let mut built_in = cells.filter(|cell| {
        let name = cell.accessible_label().map(String::from);
        name.is_some_and(|name| !own.contains(&name)) && cell.size().width > 0.0
    });
    built_in.next().expect("a built-in icon")
}

#[test]
fn a_finger_opens_the_menu_in_the_settings_too() {
    let (bench, _) = with_icons();
    open_list(&bench);
    bench.resize(PHONE);
    bench.hold(&bench.row("Tax", ROW));
    assert_eq!(bench.menu(), CompactMenu::Icon);
    assert_eq!(selected(&bench), ["Tax"]);
    bench.press_on_top("Remove…");
    assert_eq!(bench.menu(), CompactMenu::None);
    assert_eq!(bench.question(), Question::RemoveIcons);
}

#[test]
fn a_database_that_can_only_be_looked_at_has_no_menu() {
    let (bench, _) = open_to_look_at();
    open_list(&bench);
    bench.resize(PHONE);
    bench.hold(&bench.row("Without a name", ROW));
    assert_eq!(selected(&bench).len(), 1);
    assert!(bench.icon_commands().is_empty());
    assert_eq!(bench.menu(), CompactMenu::None);
}

/// Leaves pictures of the menu in the folder that the environment names.
#[test]
#[ignore = "makes pictures for people to look at"]
fn pictures_of_the_menu() {
    let out = std::env::var_os("KEEMESH_PICTURES").expect("a folder");
    let save = |bench: &Bench, name: &str| {
        bench.stage.save_picture(&Path::new(&out).join(name));
        bench.key(Key::Escape);
    };
    let (bench, _) = with_icons();
    edit_icon_of_one(&bench);
    bench.right_click(&own_cell(&bench, "Tax"));
    save(&bench, "icon-menu-editor.png");
    bench.press("Cancel");
    open_list(&bench);
    bench.right_click(&bench.row("Bank", ROW));
    save(&bench, "icon-menu-settings.png");
}
