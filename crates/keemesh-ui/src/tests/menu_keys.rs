//! The menu of a row without a mouse: with the menu key and with Shift+F10
//! (UI-13, UI-15).

use slint::{ComponentHandle, LogicalPosition, platform::Key};

use super::{
    bench::{Bench, LIST, TREE, open_filled_on_shelf},
    fingers::{DESKTOP, PHONE},
    fitting::with_text_sizes,
    sample,
};
use crate::generated::{Compact, CompactMenu, Dialog, Metrics, Shell};

/// So many entries that not all of them are in sight.
fn with_many() -> Bench {
    let (bench, _) = open_filled_on_shelf(Vec::new(), |database, now| {
        let root = database.root.uuid;
        sample::group(database, root, "Shopping", 1, now)?;
        for number in 0..60 {
            let title = format!("Entry {number:02}");
            let usual = sample::usual(&title, "somebody", "https://one.example", 0);
            sample::entry(database, root, &usual, now, |_| Ok(()))?;
        }
        Ok(())
    });
    bench
}

impl Bench {
    /// Clicks on the first row of a menu that begins right below this row.
    fn click_first_below(&self, name: &str, list: &str) {
        let row = self.row(name, list);
        let (corner, size) = (row.absolute_position(), row.size());
        let first = self.window.global::<Metrics>().get_menu_row() / 2.0 + 4.0;
        self.tap_at(LogicalPosition::new(
            corner.x + 60.0,
            corner.y + size.height + first,
        ));
        self.settle();
    }
}

#[test]
fn the_menu_key_opens_the_menu_of_the_row_in_the_table() {
    with_text_sizes(|text_size| {
        let bench = with_many();
        bench.enlarge(text_size);
        bench.resize(DESKTOP);
        bench.select("Entry 01");
        // The row is out of sight, and comes back for its menu.
        bench.scroll_list_to("Entry 40");
        assert!(!bench.rows(LIST).contains(&"Entry 01".to_owned()));
        bench.key(Key::Menu);
        bench.click_first_below("Entry 01", LIST);
        assert_eq!(bench.text_in("Title"), "Entry 01");
        bench.press("Cancel");
        // The other key, and on with the keyboard.
        bench.select("Entry 02");
        bench.key_with(Key::Shift, Key::F10);
        bench.take_row(1);
        assert_eq!(bench.text_in("Title"), "Entry 02");
    });
}

#[test]
fn the_menu_key_opens_the_menu_of_the_row_in_the_tree() {
    with_text_sizes(|text_size| {
        let bench = with_many();
        bench.enlarge(text_size);
        bench.resize(DESKTOP);
        let dialog = || bench.window.global::<Shell>().get_dialog();
        bench.select_in_tree("Shopping");
        bench.key(Key::Menu);
        bench.take_row(3);
        assert_eq!(
            (dialog(), &*bench.text_in("Name")),
            (Dialog::Group, "Shopping")
        );
        bench.press("Cancel");
        bench.select_in_tree("Entry 01");
        bench.scroll_tree_to("Entry 40");
        assert!(!bench.rows(TREE).contains(&"Entry 01".to_owned()));
        bench.key_with(Key::Shift, Key::F10);
        bench.click_first_below("Entry 01", TREE);
        assert_eq!(bench.text_in("Title"), "Entry 01");
    });
}

/// F10 alone and other keys with Shift open nothing.
#[test]
fn only_these_keys_open_the_menu() {
    let bench = with_many();
    bench.select("Entry 01");
    bench.key(Key::F10);
    bench.take_row(1);
    // The arrow has moved the selection, and Enter opens the entry.
    assert_eq!(bench.text_in("Title"), "Entry 02");
}

/// A tablet with a keyboard has the compact layout too.
#[test]
fn the_menu_key_works_in_the_compact_layout() {
    let bench = with_many();
    bench.resize(PHONE);
    let compact = bench.window.global::<Compact>();
    let ends = |name: &str| {
        let row = bench.row(name, TREE);
        row.absolute_position().y + row.size().height
    };
    bench.key(Key::Home);
    for (name, menu) in [
        ("Shopping", CompactMenu::Group),
        ("Entry 00", CompactMenu::Entry),
    ] {
        bench.key(Key::DownArrow);
        assert_eq!(bench.marked(TREE).as_deref(), Some(name));
        bench.key(Key::Menu);
        assert_eq!(compact.get_menu(), menu);
        assert!((compact.get_menu_y() - ends(name)).abs() < 1.0);
        bench.key(Key::Escape);
        assert_eq!(compact.get_menu(), CompactMenu::None);
    }
}
