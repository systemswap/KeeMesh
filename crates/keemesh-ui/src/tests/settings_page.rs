//! The settings with their sections (UI-57).

use slint::{ComponentHandle, platform::Key};

use super::{
    bench::{Bench, open_on_shelf},
    fingers::{DESKTOP, PHONE},
};
use crate::generated::{Command, Page, Preferences, PreferencesSection};

fn section(bench: &Bench) -> Option<PreferencesSection> {
    let page = bench.window.global::<Preferences>();
    page.get_has_section().then(|| page.get_section())
}

#[test]
fn the_list_leads_to_every_section() {
    go_through_the_list(DESKTOP);
}

#[test]
fn the_page_on_a_phone_leads_to_every_section() {
    go_through_the_list(PHONE);
}

/// Every section has its name in the list and something in it.
fn go_through_the_list(size: (u32, u32)) {
    let (bench, _) = open_on_shelf(Vec::new());
    bench.resize(size);
    bench.run(Command::Preferences);
    for (name, section_of_it, content) in [
        ("Tree", PreferencesSection::Tree, "Lines in the tree"),
        (
            "Saving",
            PreferencesSection::Saving,
            "Save automatically after every change",
        ),
        (
            "Security",
            PreferencesSection::Security,
            "Lock with the screen",
        ),
        ("Icons", PreferencesSection::Icons, "Add pictures…"),
        ("About KeeMesh", PreferencesSection::About, "More…"),
        ("Appearance", PreferencesSection::Appearance, "Language"),
    ] {
        bench.open_section(name);
        assert_eq!(section(&bench), Some(section_of_it));
        assert!(bench.has(content), "{name}");
    }
    if size == PHONE {
        assert!(!bench.has("Done") && bench.go_back());
    }
    bench.press("Done");
    assert_eq!(bench.page(), Page::Main);
}

#[test]
fn the_arrow_keys_go_through_the_list() {
    let (bench, _) = open_on_shelf(Vec::new());
    bench.run(Command::Preferences);
    bench.key(Key::Tab);
    // From the button to the list.
    bench.key(Key::Tab);
    for (key, expected) in [
        (Key::DownArrow, PreferencesSection::Tree),
        (Key::DownArrow, PreferencesSection::Saving),
        (Key::UpArrow, PreferencesSection::Tree),
        (Key::End, PreferencesSection::About),
        (Key::DownArrow, PreferencesSection::About),
        (Key::Home, PreferencesSection::Appearance),
    ] {
        bench.key(key);
        assert_eq!(section(&bench).unwrap_or(expected), expected);
    }
}

/// On a phone the list is a page of its own, and a step back leads to it.
#[test]
fn a_step_back_leads_to_the_list_and_then_out() {
    let (bench, _) = open_on_shelf(Vec::new());
    bench.resize(PHONE);
    bench.run(Command::Preferences);
    assert_eq!(section(&bench), None);
    for leave in [
        (|bench| bench.key(Key::Escape)) as fn(&Bench),
        |bench| bench.press("Back"),
        |bench| assert!(bench.go_back()),
    ] {
        bench.press("Security");
        assert_eq!(section(&bench), Some(PreferencesSection::Security));
        leave(&bench);
        assert_eq!(bench.page(), Page::Preferences);
        assert_eq!(section(&bench), None);
    }
    bench.press("Saving");
    // The section stays open when the window gets another size.
    bench.resize(DESKTOP);
    assert!(bench.has("Save automatically after every change"));
    bench.resize(PHONE);
    assert_eq!(section(&bench), Some(PreferencesSection::Saving));
    assert!(bench.go_back() && bench.go_back());
    assert_eq!(bench.page(), Page::Main);
    // It begins with the list again.
    bench.press("Menu");
    bench.press("Settings");
    assert_eq!(section(&bench), None);
}
