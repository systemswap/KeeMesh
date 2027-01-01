//! The compact layout with the fingers: the list, the page of an entry, the
//! bar, the menus and the way back (UI-20 to UI-27).

use i_slint_backend_testing::{AccessibleRole, ElementHandle, ElementRoot};
use keemesh_core::model::{Time, Value};
use slint::{ComponentHandle, LogicalPosition, Model, platform::Key};

use super::{
    bench::{Bench, LIST, TREE, open_filled_on_shelf},
    fingers::{DESKTOP, PHONE, SMALLEST},
    fitting::with_text_sizes,
    sample,
};
use crate::generated::{
    Browser, Command, Compact, CompactMenu, Details, Dialog, Page, Question, Shell,
};

/// A program in the size of a phone with a database that is open: two groups
/// with an entry each, a group inside, and an entry at the top. The groups are
/// closed.
pub(super) fn on_a_phone() -> Bench {
    let (bench, _) = open_filled_on_shelf(Vec::new(), |database, now| {
        let root = database.root.uuid;
        let bank = sample::group(database, root, "Bank", 66, now)?;
        let home = sample::group(database, root, "Home", 60, now)?;
        let inner = sample::group(database, bank, "Cards", 66, now)?;
        for (group, title) in [
            (bank, "Account"),
            (inner, "Credit card"),
            (home, "Heating"),
            (root, "Mail"),
        ] {
            let usual = sample::usual(title, "somebody", "https://site.example", 0);
            sample::entry(database, group, &usual, now, |version| {
                if title == "Heating" {
                    let times = version.times.get_or_insert_default();
                    times.expires = Value::Known(true);
                    times.expiry = Value::Known(Time::from_seconds(now.seconds() - 60));
                }
                Ok(())
            })?;
        }
        for group in &mut database.root.groups {
            group.expanded = Value::Known(false);
            for inner in &mut group.groups {
                inner.expanded = Value::Known(false);
            }
        }
        Ok(())
    });
    bench.resize(PHONE);
    bench
}

impl Bench {
    pub(super) fn title(&self) -> String {
        self.window.global::<Details>().get_title().into()
    }

    /// Whether a field of the entry has this value and it is not hidden.
    pub(super) fn shows(&self, value: &str) -> bool {
        let fields = self.window.global::<Details>().get_fields();
        fields.iter().any(|field| field.value == value)
    }

    pub(super) fn menu(&self) -> CompactMenu {
        self.window.global::<Compact>().get_menu()
    }

    /// The visible elements with this role.
    pub(super) fn with_role(&self, role: AccessibleRole) -> Vec<ElementHandle> {
        let window = ElementRoot::root_element(&self.window);
        let mut found = window
            .query_descendants()
            .match_accessible_role(role)
            .find_all();
        found.retain(|element| element.size().width > 0.0);
        found
    }

    fn commands(&self) -> Vec<Command> {
        let entries = self.window.global::<Compact>().get_menu_entries();
        entries.iter().map(|entry| entry.command).collect()
    }

    /// Taps the row of the tree with this name.
    #[track_caller]
    pub(super) fn tap_row(&self, name: &str) {
        self.tap(&self.row(name, TREE));
    }

    /// Taps a button.
    #[track_caller]
    pub(super) fn tap_button(&self, name: &str) {
        let mut buttons = self.all(name);
        buttons.retain(|button| button.accessible_role() == Some(AccessibleRole::Button));
        assert_eq!(buttons.len(), 1, "buttons with the name \"{name}\"");
        self.tap(&buttons[0]);
    }
}

#[test]
fn groups_open_in_place() {
    let bench = on_a_phone();
    assert_eq!(bench.page(), Page::Main);
    assert_eq!(bench.rows(TREE), ["Example", "Bank", "Home", "Mail"]);
    bench.tap_row("Bank");
    // The content is below the group, and nothing else has gone (UI-21).
    assert_eq!(
        bench.rows(TREE),
        ["Example", "Bank", "Cards", "Account", "Home", "Mail"]
    );
    assert_eq!(bench.marked(TREE).as_deref(), Some("Bank"));
    bench.tap_row("Cards");
    bench.tap_row("Bank");
    assert_eq!(bench.rows(TREE), ["Example", "Bank", "Home", "Mail"]);
    // The group inside is still open.
    bench.tap_row("Bank");
    assert_eq!(
        bench.rows(TREE),
        [
            "Example",
            "Bank",
            "Cards",
            "Credit card",
            "Account",
            "Home",
            "Mail"
        ]
    );
    // There is no second list, and nothing keeps its content.
    assert_eq!(bench.rows(LIST), Vec::<String>::new());
    assert_eq!(
        bench.window.global::<Browser>().get_entries().row_count(),
        0
    );
}

#[test]
fn a_tap_opens_the_page_of_an_entry() {
    let bench = on_a_phone();
    bench.tap_row("Bank");
    bench.tap_row("Account");
    assert_eq!(
        (bench.page(), bench.title().as_str()),
        (Page::Entry, "Account")
    );
    // The list is not kept behind the page.
    assert_eq!(bench.rows(TREE), Vec::<String>::new());
    assert_eq!(bench.window.global::<Browser>().get_tree().row_count(), 0);
    bench.press("Show Password");
    assert!(bench.shows("Kv7-invented-Rw2"));

    // Back, and everything is as it was.
    bench.tap_button("Back");
    assert_eq!(bench.page(), Page::Main);
    assert_eq!(
        bench.rows(TREE),
        ["Example", "Bank", "Cards", "Account", "Home", "Mail"]
    );
    assert_eq!(bench.marked(TREE).as_deref(), Some("Account"));
    assert!(!bench.window.global::<Details>().get_has_entry());
    // What was shown is hidden again (SEC-30).
    bench.tap_row("Account");
    assert_eq!(bench.page(), Page::Entry);
    assert!(!bench.shows("Kv7-invented-Rw2"));
}

#[test]
fn the_keyboard_opens_groups_and_entries_too() {
    let bench = on_a_phone();
    bench.tap_row("Bank");
    bench.key(Key::DownArrow);
    bench.key(Key::DownArrow);
    assert_eq!(bench.marked(TREE).as_deref(), Some("Account"));
    bench.key(Key::Return);
    assert_eq!(
        (bench.page(), bench.title().as_str()),
        (Page::Entry, "Account")
    );
    bench.key(Key::Escape);
    assert_eq!(bench.page(), Page::Main);
    bench.key(Key::Home);
    bench.key(Key::DownArrow);
    bench.key(Key::Return);
    assert_eq!(bench.rows(TREE), ["Example", "Bank", "Home", "Mail"]);
}

#[test]
fn the_list_stands_where_it_was_after_an_entry() {
    let folder = std::sync::Arc::new(keemesh_platform::testing::TestFolder::new());
    let path = folder.path().join("Large.kdbx");
    sample::large(&path, 3, 80);
    let bench = Bench::with(folder, super::bench::Setup::default());
    bench.desk.borrow_mut().open_at_start(path);
    bench.resize(PHONE);
    bench.unlock();
    bench.swipe(-500.0);
    bench.swipe(-300.0);
    let stand = |bench: &Bench| {
        let row = bench.row("Entry 000-0014", TREE);
        (bench.rows(TREE), row.absolute_position().y)
    };
    let before = stand(&bench);
    assert!(before.0.len() < 40, "only what is visible has a row");
    assert!(!before.0.contains(&"Large".to_owned()), "{before:?}");

    bench.tap_row("Entry 000-0014");
    assert_eq!(bench.page(), Page::Entry);
    bench.go_back();
    assert_eq!(stand(&bench), before);

    // The same after the search, and for the matches themselves.
    bench.tap_button("Search");
    bench.type_text("001-0");
    bench.swipe(-400.0);
    let match_at = |bench: &Bench| {
        let row = bench.row("Entry 001-0010", LIST);
        row.absolute_position().y
    };
    let place = match_at(&bench);
    bench.tap(&bench.row("Entry 001-0010", LIST));
    assert_eq!(bench.title(), "Entry 001-0010");
    bench.go_back();
    assert!((match_at(&bench) - place).abs() < 0.5);
    // Other matches begin at the top.
    bench.enter("Search", "002-0");
    assert_eq!(bench.rows(LIST)[0], "Entry 002-0000");
    bench.go_back();
    assert_eq!(stand(&bench), before);
}

#[test]
fn a_finger_that_rests_opens_the_menu_of_the_row() {
    let bench = on_a_phone();
    bench.tap_row("Bank");
    bench.hold(&bench.row("Account", TREE));
    assert_eq!(
        (bench.page(), bench.menu()),
        (Page::Main, CompactMenu::Entry)
    );
    assert_eq!(bench.window.global::<Compact>().get_menu_title(), "Account");
    let commands = bench.commands();
    for command in [
        Command::EditEntry,
        Command::CopyUserName,
        Command::CopyPassword,
        Command::MoveEntry,
        Command::DeleteEntry,
    ] {
        assert!(commands.contains(&command), "{command:?} in {commands:?}");
    }
    // There is no code, so there is nothing to copy (UI-23).
    assert!(!commands.contains(&Command::CopyCode));
    bench.tap_button("Copy password");
    assert_eq!(bench.menu(), CompactMenu::None);
    assert_eq!(bench.clipboard.text().as_deref(), Some("Kv7-invented-Rw2"));
    assert!(bench.has_text("Clipboard"), "{:?}", bench.names());

    // A group has the same menu as in the wide layout, and does not open.
    bench.hold(&bench.row("Home", TREE));
    assert_eq!(bench.menu(), CompactMenu::Group);
    assert_eq!(bench.window.global::<Compact>().get_menu_title(), "Home");
    assert!(bench.commands().contains(&Command::EditGroup));
    assert!(!bench.has("Heating"));
    // A tap beside the menu only closes it.
    bench.swipe_from(LogicalPosition::new(20.0, 700.0), 0.0);
    assert_eq!(
        (bench.page(), bench.menu()),
        (Page::Main, CompactMenu::None)
    );
    assert_eq!(bench.marked(TREE).as_deref(), Some("Home"));
}

#[test]
fn a_finger_that_moves_only_scrolls() {
    let bench = on_a_phone();
    bench.resize(SMALLEST);
    for group in ["Home", "Bank", "Cards"] {
        bench.tap_row(group);
    }
    let before = bench.row("Account", TREE).absolute_position().y;
    let start = super::fingers::middle(&bench.row("Account", TREE));
    bench.swipe_from(start, -60.0);
    assert!(bench.row("Account", TREE).absolute_position().y < before);
    assert_eq!(
        (bench.page(), bench.menu()),
        (Page::Main, CompactMenu::None)
    );
    assert_eq!(bench.marked(TREE).as_deref(), Some("Cards"));
}

#[test]
fn the_search_takes_the_place_of_the_bar() {
    let bench = on_a_phone();
    bench.tap_row("Bank");
    bench.tap_button("Search");
    assert!(!bench.has("New"), "{:?}", bench.names());
    // The tree stays until something is entered. The keyboard is in the field
    // at once.
    assert!(!bench.rows(TREE).is_empty());
    bench.type_text("card");
    assert_eq!(bench.text_in("Search"), "card");
    assert_eq!(bench.rows(LIST), ["Credit card"]);
    assert_eq!(bench.rows(TREE), Vec::<String>::new());
    // The match says where it is (UI-25).
    let description = bench.row("Credit card", LIST).accessible_description();
    let description = description.unwrap_or_default();
    assert!(description.contains("Bank"), "{description}");

    bench.tap(&bench.row("Credit card", LIST));
    assert_eq!(
        (bench.page(), bench.title().as_str()),
        (Page::Entry, "Credit card")
    );
    // First back to the matches, then to the tree as it was.
    bench.go_back();
    assert_eq!(bench.text_in("Search"), "card");
    assert_eq!(bench.rows(LIST), ["Credit card"]);
    bench.go_back();
    assert_eq!(
        bench.rows(TREE),
        ["Example", "Bank", "Cards", "Account", "Home", "Mail"]
    );
    assert!(bench.has("New"));
    assert!(!bench.go_back());
}

#[test]
fn the_filters_are_with_the_search() {
    let bench = on_a_phone();
    bench.tap_button("Search");
    bench.tap_button("Expired");
    assert_eq!(bench.rows(LIST), ["Heating"]);
    // The next tap takes the filter back.
    bench.tap_button("Expired");
    assert!(bench.rows(LIST).is_empty() && !bench.rows(TREE).is_empty());
    bench.tap_button("Attachments");
    assert!(bench.has("No entry has an attachment."));
    bench.tap_button("Back");
    assert!(bench.has("New") && !bench.rows(TREE).is_empty());
}

#[test]
fn new_belongs_to_the_marked_group() {
    let bench = on_a_phone();
    bench.tap_row("Bank");
    bench.tap_button("New");
    assert_eq!(bench.menu(), CompactMenu::New);
    assert!(bench.has("New in “Bank”"));
    assert_eq!(bench.commands(), [Command::NewEntry, Command::NewGroup]);
    bench.tap_button("New entry");
    assert_eq!(bench.page(), Page::EntryEditor);
    bench.type_text("Savings");
    bench.press("Save");
    assert_eq!(bench.page(), Page::Main);
    assert_eq!(bench.marked(TREE).as_deref(), Some("Savings"));
    assert_eq!(
        bench.rows(TREE),
        [
            "Example", "Bank", "Cards", "Account", "Savings", "Home", "Mail"
        ]
    );
    // With an entry that is marked: its group.
    bench.tap_button("New");
    assert!(bench.has("New in “Bank”"));
    bench.tap_button("New group");
    let shell = bench.window.global::<Shell>();
    assert_eq!(shell.get_dialog(), Dialog::Group);
    bench.type_text("Old");
    bench.press("Create");
    assert!(bench.rows(TREE).contains(&"Old".to_owned()));
}

#[test]
fn an_entry_is_edited_from_its_page() {
    let bench = on_a_phone();
    bench.tap_row("Mail");
    bench.tap_button("Edit entry");
    assert_eq!(bench.page(), Page::EntryEditor);
    bench.enter("Title", "Letters");
    bench.press("Save");
    assert_eq!(
        (bench.page(), bench.title().as_str()),
        (Page::Entry, "Letters")
    );
    bench.press("History (1)");
    assert_eq!(bench.page(), Page::History);
    bench.go_back();
    assert_eq!(
        (bench.page(), bench.title().as_str()),
        (Page::Entry, "Letters")
    );
    bench.go_back();
    assert_eq!(bench.marked(TREE).as_deref(), Some("Letters"));
}

#[test]
fn an_entry_that_goes_takes_its_page_along() {
    let bench = on_a_phone();
    bench.tap_row("Mail");
    bench.tap_button("Menu");
    assert_eq!(bench.menu(), CompactMenu::More);
    // The bar has a button for it.
    assert!(!bench.commands().contains(&Command::EditEntry));
    bench.tap_button("Delete entry");
    assert_eq!(
        (bench.page(), bench.question()),
        (Page::Main, Question::None)
    );
    assert!(!bench.rows(TREE).contains(&"Mail".to_owned()));

    // From the recycle bin it goes for good, so there is a question first.
    bench.tap_row("Recycle bin");
    bench.tap_row("Mail");
    bench.run(Command::DeleteEntry);
    assert_eq!(bench.question(), Question::DeleteEntryForGood);
    assert_eq!(bench.page(), Page::Entry);
    bench.go_back();
    assert_eq!(
        (bench.page(), bench.title().as_str()),
        (Page::Entry, "Mail")
    );
    bench.run(Command::DeleteEntry);
    bench.press_on_top("Delete for good");
    assert_eq!(bench.page(), Page::Main);
    assert!(!bench.rows(TREE).contains(&"Mail".to_owned()));
}

#[test]
fn an_entry_that_moves_keeps_its_page() {
    let bench = on_a_phone();
    bench.tap_row("Mail");
    bench.run(Command::MoveEntry);
    bench.select_on_top("Home");
    bench.press("Move");
    assert_eq!(
        (bench.page(), bench.title().as_str()),
        (Page::Entry, "Mail")
    );
    let path = bench.window.global::<Details>().get_path();
    assert!(path.contains("Home"), "{path}");
    bench.go_back();
    // The group is still closed, so it is marked in place of the entry.
    assert_eq!(bench.rows(TREE), ["Example", "Bank", "Home"]);
    assert_eq!(bench.marked(TREE).as_deref(), Some("Home"));
}

#[test]
fn the_bar_leads_to_the_other_databases() {
    let bench = on_a_phone();
    bench.tap_row("Bank");
    bench.tap_button("Example");
    assert_eq!(bench.menu(), CompactMenu::Databases);
    bench.tap_button("Open another database");
    assert_eq!(bench.page(), Page::Start);
    bench.create_database("Travel");
    bench.tap_button("Travel");
    // The list has both, and the bar has the name of the open one.
    let mut buttons = bench.with_role(AccessibleRole::Button);
    buttons.retain(|button| button.accessible_label().as_deref() == Some("Travel"));
    assert_eq!(buttons.len(), 2);
    bench.tap_button("Example");
    assert_eq!(bench.page(), Page::Main);
    assert!(bench.rows(TREE).contains(&"Account".to_owned()));
}

#[test]
fn every_step_back_leads_one_page_up() {
    let bench = on_a_phone();
    bench.tap_row("Mail");
    bench.tap_button("Menu");
    assert!(bench.go_back());
    assert_eq!(
        (bench.page(), bench.menu()),
        (Page::Entry, CompactMenu::None)
    );
    bench.tap_button("Edit entry");
    bench.enter("Title", "Letters");
    assert!(bench.go_back());
    assert_eq!(bench.question(), Question::LeaveEditor);
    bench.press("Discard");
    assert_eq!(
        (bench.page(), bench.title().as_str()),
        (Page::Entry, "Mail")
    );
    assert!(bench.go_back());
    assert_eq!(bench.page(), Page::Main);
    // There is nothing above the list. A phone leaves the program.
    assert!(!bench.go_back());
    assert_eq!(bench.page(), Page::Main);

    // From the start page back to the database, and from a locked one to the
    // start page. That is no circle.
    bench.run(Command::StartPage);
    assert!(bench.go_back());
    assert_eq!(bench.page(), Page::Main);
    bench.run(Command::Lock);
    assert_eq!(bench.page(), Page::Unlock);
    assert!(bench.go_back());
    assert_eq!(bench.page(), Page::Start);
    assert!(!bench.go_back());

    bench.press("New database");
    assert!(bench.go_back());
    assert_eq!(bench.page(), Page::Start);
}

#[test]
fn the_wide_layout_has_no_steps_of_the_compact_one() {
    let bench = on_a_phone();
    bench.resize(super::fingers::DESKTOP);
    bench.enter("Search", "card");
    assert!(!bench.go_back());
    assert_eq!(bench.text_in("Search"), "card");
    bench.run(Command::StartPage);
    assert!(!bench.go_back());
    assert_eq!(bench.page(), Page::Start);
}

#[test]
fn a_locked_database_has_no_open_menu() {
    let bench = on_a_phone();
    bench.tap_button("Menu");
    bench.wait(super::bench::LONG);
    assert_eq!(
        (bench.page(), bench.menu()),
        (Page::Unlock, CompactMenu::None)
    );
    assert!(bench.commands().is_empty());
}

/// What a finger has to hit is at least 48 dp high and wide (UI-02).
#[track_caller]
fn all_are_large_enough(bench: &Bench, page: &str) {
    let roles = [
        AccessibleRole::Button,
        AccessibleRole::ListItem,
        AccessibleRole::Checkbox,
        AccessibleRole::Switch,
        AccessibleRole::Tab,
    ];
    let mut found = 0;
    for role in roles {
        for element in bench.with_role(role) {
            let (size, corner) = (element.size(), element.absolute_position());
            let name = element.accessible_label().unwrap_or_default();
            found += 1;
            assert!(
                size.width >= 48.0 && size.height >= 48.0,
                "\"{name}\" on {page} is {} x {}",
                size.width,
                size.height
            );
            assert!(
                corner.x >= 0.0 && corner.x + size.width <= 320.0,
                "\"{name}\" on {page} lies at {}, {} wide",
                corner.x,
                size.width
            );
        }
    }
    assert!(found > 1, "{page} has something to touch");
}

fn is_large_enough_for_a_finger(text_size: i32) {
    let bench = on_a_phone();
    bench.enlarge(text_size);
    // Not so high that all rows of large texts could be seen, but the ones tapped here.
    bench.resize((SMALLEST.0, 640));
    bench.tap_row("Bank");
    all_are_large_enough(&bench, "the list");
    for menu in ["New", "Menu", "Example"] {
        bench.tap_button(menu);
        all_are_large_enough(&bench, menu);
        bench.go_back();
    }
    bench.hold(&bench.row("Account", TREE));
    all_are_large_enough(&bench, "the menu of a row");
    bench.go_back();
    bench.tap_row("Account");
    all_are_large_enough(&bench, "the page of an entry");
    bench.tap_button("Copy Password");
    all_are_large_enough(&bench, "the page with the note");
    bench.go_back();
    bench.tap_button("Search");
    bench.type_text("card");
    all_are_large_enough(&bench, "the search");
}

#[test]
fn everything_is_large_enough_for_a_finger() {
    with_text_sizes(is_large_enough_for_a_finger);
}

/// The whole row leads to the history, also where its text is, and what a
/// row or a strip has at its end stands at the right edge.
#[test]
fn a_row_can_be_tapped_everywhere() {
    let bench = on_a_phone();
    bench.tap_row("Mail");
    bench.run(Command::EditEntry);
    bench.enter("Title", "Letters");
    bench.press("Save");
    assert_eq!(bench.page(), Page::Entry);
    for from_left in [0.05, 0.3, 0.7, 0.95] {
        let mut row = bench.all("History (1)");
        row.retain(|row| row.accessible_role() == Some(AccessibleRole::Button));
        assert_eq!(row.len(), 1);
        let (corner, size) = (row[0].absolute_position(), row[0].size());
        assert!(size.width > 300.0, "{size:?}");
        bench.tap_at(LogicalPosition::new(
            corner.x + size.width * from_left,
            corner.y + size.height / 2.0,
        ));
        assert_eq!(bench.page(), Page::History, "{from_left}");
        bench.key(Key::Escape);
        assert_eq!(bench.page(), Page::Entry);
    }

    bench.run(Command::CopyUserName);
    let clear = &bench.all("Clear the clipboard now")[0];
    let right = clear.absolute_position().x + clear.size().width;
    let width = f32::from(u16::try_from(PHONE.0).unwrap());
    assert!(right > width - 8.0 && right <= width, "{right}");
}

/// The bar says which database it is until it needs the room for the title of
/// the entry.
#[test]
fn the_page_of_an_entry_names_the_database() {
    let bench = on_a_phone();
    bench.tap_row("Mail");
    // The keyboard of the system leaves that much.
    bench.resize((PHONE.0, 320));
    let compact = bench.window.global::<Compact>();
    let in_the_bar = |name| {
        let found = bench.all(name);
        found.iter().any(|text| text.absolute_position().y < 48.0)
    };
    assert!(!compact.get_title_is_hidden());
    assert!(in_the_bar("Example"));
    bench.swipe(-200.0);
    assert!(compact.get_title_is_hidden());
    assert!(!in_the_bar("Example"));
}

/// The button is as wide as the field above it, and the wide layout keeps the
/// small one.
#[test]
fn unlocking_is_in_reach_of_both_thumbs() {
    let bench = on_a_phone();
    bench.run(Command::Lock);
    assert_eq!(bench.page(), Page::Unlock);
    let width = |role, name: &str| {
        let mut found = bench.all(name);
        found.retain(|element| element.accessible_role() == Some(role));
        found[0].size().width
    };
    let field = width(AccessibleRole::TextInput, "Master password");
    assert!(field > 300.0, "{field}");
    assert_eq!(width(AccessibleRole::Button, "Unlock"), field);
    bench.resize(DESKTOP);
    assert!(width(AccessibleRole::Button, "Unlock") < 200.0);
}
