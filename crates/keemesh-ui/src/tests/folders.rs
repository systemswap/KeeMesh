//! Going into the groups in the compact layout instead of unfolding them
//! (UI-21).

use std::sync::Arc;

use keemesh_platform::testing::TestFolder;
use slint::{ComponentHandle, Model, platform::Key};

use super::{
    bench::{Bench, LIST, Setup, TREE, open_filled_on_shelf},
    compact::on_a_phone,
    fingers::{DESKTOP, PHONE, SMALLEST, middle},
    sample,
};
use crate::generated::{Command, Compact, CompactMenu, Page};

/// A name of the way above the list that leads back to its group.
const STEP: &str = "WayStep";

const TOP: [&str; 4] = ["Example", "Bank", "Home", "Mail"];

impl Bench {
    /// Turns the setting over in which form the groups open.
    pub(super) fn change_form(&self) {
        self.run(Command::Preferences);
        self.open_section("Appearance");
        self.scroll_to("Unfold groups in the list");
        self.switch("Unfold groups in the list");
        self.go_back();
        self.go_back();
        assert_eq!(self.page(), Page::Main);
    }

    /// The names above the list, from the topmost group on.
    fn way(&self) -> Vec<String> {
        let way = self.window.global::<Compact>().get_way();
        way.iter().map(Into::into).collect()
    }
}

fn with_folders() -> Bench {
    let bench = on_a_phone();
    bench.change_form();
    bench
}

#[test]
fn a_tap_goes_into_a_group() {
    let bench = with_folders();
    assert_eq!(bench.rows(TREE), TOP[1..]);
    assert_eq!(bench.way(), Vec::<String>::new());
    bench.tap_row("Bank");
    // Only its content, and the way to it above.
    assert_eq!(bench.rows(TREE), ["Cards", "Account"]);
    assert_eq!(bench.way(), ["Example", "Bank"]);
    bench.tap_row("Cards");
    assert_eq!(bench.rows(TREE), ["Credit card"]);
    assert_eq!(bench.way(), ["Example", "Bank", "Cards"]);

    bench.tap_row("Credit card");
    assert_eq!(
        (bench.page(), bench.title()),
        (Page::Entry, "Credit card".into())
    );
    for expected in [&["Example", "Bank", "Cards"][..], &["Example", "Bank"], &[]] {
        assert!(bench.go_back());
        assert_eq!(
            (bench.page(), bench.way()),
            (
                Page::Main,
                expected.iter().map(ToString::to_string).collect()
            )
        );
    }
    assert_eq!(bench.rows(TREE), TOP[1..]);
    assert!(!bench.go_back());
}

#[test]
fn a_name_above_the_list_leads_back_to_its_group() {
    let bench = with_folders();
    bench.tap_row("Bank");
    bench.tap_row("Cards");
    bench.tap(&bench.row("Bank", STEP));
    assert_eq!(
        (bench.way(), bench.rows(TREE)),
        (
            vec!["Example".to_owned(), "Bank".to_owned()],
            vec!["Cards".to_owned(), "Account".to_owned()]
        )
    );
    bench.tap_row("Cards");
    bench.tap(&bench.row("Example", STEP));
    assert_eq!(
        (bench.way().len(), bench.rows(TREE)),
        (0, TOP[1..].iter().map(ToString::to_string).collect())
    );
    // The step back is not undone by another one.
    assert!(!bench.go_back());
}

/// The last name is where the user is. It leads nowhere, and it is in view.
#[test]
fn the_end_of_a_long_way_is_in_view() {
    const NAMES: [&str; 4] = [
        "Family and friends",
        "Insurances",
        "Everything about the car",
        "Older contracts",
    ];
    let (bench, _) = open_filled_on_shelf(Vec::new(), |database, now| {
        let mut group = database.root.uuid;
        for name in NAMES {
            group = sample::group(database, group, name, 48, now)?;
        }
        Ok(())
    });
    bench.resize(SMALLEST);
    bench.change_form();
    for name in NAMES {
        bench.tap_row(name);
    }
    assert!(bench.has("There is nothing in this group."));
    assert_eq!(bench.way().len(), 5);
    let last = bench.all(NAMES[3]).pop().unwrap();
    let (left, width) = (last.absolute_position().x, last.size().width);
    assert!(left > 0.0 && left + width <= 320.0, "{left} {width}");
    assert!(!bench.rows(STEP).contains(&"Example".to_owned()));
    // A finger brings the beginning into view.
    bench.swipe_aside(middle(&last), 600.0);
    bench.tap(&bench.row("Example", STEP));
    assert_eq!(bench.rows(TREE), [NAMES[0]]);
}

#[test]
fn a_list_stands_where_it_was_left() {
    let folder = Arc::new(TestFolder::new());
    let path = folder.path().join("Large.kdbx");
    sample::large(&path, 40, 80);
    let bench = Bench::with(folder, Setup::default());
    bench.desk.borrow_mut().open_at_start(path);
    bench.resize(PHONE);
    bench.unlock();
    bench.change_form();
    let stand = |name: &str| bench.row(name, TREE).absolute_position().y;
    bench.swipe(-400.0);
    let group = bench.rows(TREE).swap_remove(4);
    let before = stand(&group);
    bench.tap_row(&group);
    // A group begins at its top.
    let first = bench.rows(TREE).swap_remove(0);
    assert!(first.ends_with("-0000"), "{first}");
    bench.swipe(-500.0);
    let entry = bench.rows(TREE).swap_remove(3);
    let inside = stand(&entry);
    bench.tap_row(&entry);
    assert_eq!(bench.page(), Page::Entry);
    bench.go_back();
    assert!((stand(&entry) - inside).abs() < 0.5);
    bench.go_back();
    assert!((stand(&group) - before).abs() < 0.5);
}

#[test]
fn something_new_comes_into_the_group_that_is_shown() {
    let bench = with_folders();
    bench.tap_row("Bank");
    // The menu of a row marks it. The bar belongs to the whole list all the same.
    bench.hold(&bench.row("Cards", TREE));
    assert_eq!(bench.menu(), CompactMenu::Group);
    bench.go_back();
    bench.tap_button("New");
    assert!(bench.has("New in “Bank”"));
    bench.tap_button("New entry");
    bench.type_text("Savings");
    bench.press("Save");
    assert_eq!(bench.rows(TREE), ["Cards", "Account", "Savings"]);
    assert_eq!(bench.marked(TREE).as_deref(), Some("Savings"));

    bench.tap_button("New");
    bench.tap_button("New group");
    bench.type_text("Old");
    bench.press("Create");
    assert_eq!(bench.rows(TREE), ["Cards", "Old", "Account", "Savings"]);
    assert_eq!(bench.way(), ["Example", "Bank"]);
    // A group with nothing in it can be opened as well.
    bench.tap_row("Old");
    assert_eq!(bench.way(), ["Example", "Bank", "Old"]);
    assert!(bench.has("There is nothing in this group."));
    bench.go_back();
    // At the top it is the topmost group.
    bench.go_back();
    bench.tap_button("New");
    assert!(bench.has("New in “Example”"));
}

#[test]
fn a_match_leads_back_to_the_group_that_was_shown() {
    let bench = with_folders();
    bench.tap_row("Home");
    bench.tap_button("Search");
    assert_eq!(bench.rows(TREE), ["Heating"]);
    bench.type_text("card");
    assert_eq!(bench.rows(LIST), ["Credit card"]);
    bench.tap(&bench.row("Credit card", LIST));
    assert_eq!(bench.title(), "Credit card");
    bench.go_back();
    assert_eq!(bench.rows(LIST), ["Credit card"]);
    bench.go_back();
    assert_eq!(
        (bench.way(), bench.rows(TREE)),
        (
            vec!["Example".to_owned(), "Home".to_owned()],
            vec!["Heating".to_owned()]
        )
    );
}

#[test]
fn a_group_that_goes_leads_to_a_place_that_exists() {
    let bench = with_folders();
    bench.tap_row("Bank");
    bench.hold(&bench.row("Cards", TREE));
    bench.run(Command::DeleteGroup);
    if bench.question() != crate::generated::Question::None {
        bench.press_on_top("Delete");
    }
    assert_eq!(bench.way(), ["Example", "Bank"]);
    assert_eq!(bench.rows(TREE), ["Account"]);
}

#[test]
fn the_form_follows_the_setting_and_the_layout() {
    let bench = with_folders();
    bench.tap_row("Bank");
    bench.resize(DESKTOP);
    // Beside the list the tree has the groups alone, and the same one is marked.
    assert_eq!(bench.marked(TREE).as_deref(), Some("Bank"));
    assert!(!bench.rows(TREE).contains(&"Mail".to_owned()));
    assert_eq!(bench.rows(LIST), ["Account"]);
    bench.resize(PHONE);
    assert_eq!(
        (bench.way(), bench.rows(TREE)),
        (
            vec!["Example".to_owned(), "Bank".to_owned()],
            vec!["Cards".to_owned(), "Account".to_owned()]
        )
    );
    bench.change_form();
    assert_eq!(bench.way(), Vec::<String>::new());
    assert_eq!(bench.marked(TREE).as_deref(), Some("Bank"));
    assert!(bench.rows(TREE).contains(&"Mail".to_owned()));
}

#[test]
fn the_keyboard_goes_in_and_out() {
    let bench = with_folders();
    bench.key(Key::Home);
    assert_eq!(bench.marked(TREE).as_deref(), Some("Bank"));
    bench.key(Key::Return);
    assert_eq!(bench.way(), ["Example", "Bank"]);
    bench.key(Key::DownArrow);
    bench.key(Key::RightArrow);
    assert_eq!(bench.way(), ["Example", "Bank", "Cards"]);
    bench.key(Key::Escape);
    assert_eq!(bench.way(), ["Example", "Bank"]);
    // Where the user comes from is marked.
    assert_eq!(bench.marked(TREE).as_deref(), Some("Cards"));
    bench.key(Key::End);
    bench.key(Key::Return);
    assert_eq!(
        (bench.page(), bench.title()),
        (Page::Entry, "Account".into())
    );
}

/// The names of the groups are secret (SEC-30).
#[test]
fn the_way_is_forgotten_with_the_database() {
    let bench = with_folders();
    bench.tap_row("Bank");
    bench.run(Command::Lock);
    assert_eq!(bench.way(), Vec::<String>::new());
    bench.unlock();
    assert!(!bench.rows(TREE).is_empty());
}
