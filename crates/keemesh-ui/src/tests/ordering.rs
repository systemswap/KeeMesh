//! The order that the user gives to the entries of a group, in the list and in
//! the tree (UI-15).

use std::path::PathBuf;

use i_slint_backend_testing::ElementHandle;
use keemesh_core::edit;
use slint::{ComponentHandle, LogicalPosition, Model, platform::Key};

use super::{
    bench::{Bench, LIST, TREE, open_filled_on_shelf, open_to_look_at, start_again},
    dragging::{Part, inside},
    fingers::PHONE,
    fitting::with_text_sizes,
    sample,
};
use crate::generated::{Browser, Command, TargetGroup};
use Part::{Lower, Middle, Upper};

/// ```text
/// 0 Example
/// 1   Shops
/// 2     Delta
/// 3     Bravo
/// 4     Alpha
/// 5     Charlie
/// 6   Bank
/// 7     Yankee
/// 8     Papa
/// ```
///
/// "Shops" is selected.
fn with_entries() -> (Bench, PathBuf) {
    let (bench, file) = open_filled_on_shelf(Vec::new(), |database, now| {
        let root = database.root.uuid;
        let shops = sample::group(database, root, "Shops", 1, now)?;
        let bank = sample::group(database, root, "Bank", 1, now)?;
        for (group, title) in [
            (shops, "Delta"),
            (shops, "Bravo"),
            (shops, "Alpha"),
            (shops, "Charlie"),
            (bank, "Yankee"),
            (bank, "Papa"),
        ] {
            let usual = sample::usual(title, title, "", 0);
            sample::entry(database, group, &usual, now, |_| Ok(()))?;
        }
        Ok(())
    });
    bench.select_in_tree("Shops");
    (bench, file)
}

const SHOPS: [&str; 4] = ["Delta", "Bravo", "Alpha", "Charlie"];

impl Bench {
    /// A place beside a gap of the list, a little above or below it.
    fn at_gap(&self, gap: usize, is_above: bool) -> LogicalPosition {
        let rows = self.rows(LIST);
        let (row, is_lower) = if gap == 0 || (!is_above && gap < rows.len()) {
            (gap, false)
        } else {
            (gap - 1, true)
        };
        let row = self.row(&rows[row], LIST);
        let (corner, size) = (row.absolute_position(), row.size());
        let part = if is_lower { 0.8 } else { 0.2 };
        LogicalPosition::new(corner.x + 200.0, corner.y + size.height * part)
    }

    /// The number of rows above the line in the list.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn line_in_list(&self) -> Option<usize> {
        let line = ElementHandle::find_by_element_type_name(&self.window, "DropLine").next()?;
        let first = ElementHandle::find_by_element_type_name(&self.window, LIST).next();
        let first = first.unwrap();
        let from_top = line.absolute_position().y + line.size().height / 2.0;
        assert!(line.absolute_position().x > first.absolute_position().x);
        let gap = (from_top - first.absolute_position().y) / first.size().height;
        assert!((gap - gap.round()).abs() < 0.01, "{gap}");
        Some(gap.round() as usize + first.accessible_item_index().unwrap())
    }

    fn entries_of_shops(&self) -> Vec<String> {
        self.rows(TREE)[2..6].to_vec()
    }

    fn can_order(&self) -> bool {
        self.window.global::<Browser>().get_can_order()
    }
}

fn an_entry_falls_at_the_line_of_the_list(text_size: i32) {
    let (bench, file) = with_entries();
    bench.enlarge(text_size);
    // All rows can be seen.
    bench.window.global::<Browser>().set_list_height(400.0);
    bench.redraw();
    assert_eq!(bench.rows(LIST), SHOPS);
    let mut expected: Vec<String> = SHOPS.map(String::from).to_vec();
    for (own, gap, is_above) in [
        (0, 2, true),
        (0, 4, true),
        (3, 0, false),
        (3, 1, false),
        (2, 1, true),
        (1, 3, false),
        (1, 4, true),
    ] {
        let to = bench.at_gap(gap, is_above);
        let entry = expected[own].clone();
        bench.carry(&bench.row(&entry, LIST), to);
        assert_eq!(bench.line_in_list(), Some(gap), "{entry}, {gap}");
        bench.let_go(to);
        assert_eq!(bench.line_in_list(), None);
        // The row is where the line was, without the row itself above it.
        let place = if own < gap { gap - 1 } else { gap };
        let moved = expected.remove(own);
        expected.insert(place, moved);
        assert_eq!(bench.rows(LIST), expected, "{entry}, {gap}");
        assert_eq!(bench.entries_of_shops(), expected);
        assert_eq!(inside(&file, "Shops"), expected.join(" "));
        assert_eq!(bench.marked(LIST), Some(entry.clone()));
        assert_eq!(bench.marked(TREE), Some(entry));
    }
}

#[test]
fn an_entry_falls_in_the_list_where_the_line_is() {
    with_text_sizes(an_entry_falls_at_the_line_of_the_list);
}

/// The rows of the tree before and after, for entries and groups at all kinds of
/// places.
#[test]
fn a_row_of_the_tree_falls_where_the_line_is() {
    let (bench, _) = with_entries();
    let (mut count, mut without_line) = (0, 0);
    for (object, row, part, column) in [
        // In its own group, up and down.
        ("Charlie", "Delta", Upper, 2),
        ("Charlie", "Alpha", Lower, 2),
        ("Delta", "Alpha", Middle, 2),
        // Between two groups, above and below the entries.
        ("Alpha", "Bank", Upper, 1),
        ("Yankee", "Shops", Upper, 1),
        ("Bravo", "Example", Lower, 1),
        // Into another group, between its entries.
        ("Papa", "Shops", Lower, 2),
        ("Papa", "Delta", Upper, 2),
        // A group between entries, and beside a group.
        ("Bank", "Delta", Upper, 2),
        ("Bank", "Yankee", Lower, 1),
        ("Shops", "Bank", Lower, 1),
        // Below everything.
        ("Charlie", "Alpha", Lower, 1),
    ] {
        let before = bench.rows(TREE);
        let from = before.iter().position(|row| row == object).unwrap();
        // The rows of a group go with it.
        let tree = bench.window.global::<Browser>().get_tree();
        let level = |row| tree.row_data(row).map_or(0, |row| row.level);
        let inside = (from + 1..).take_while(|&row| level(row) > level(from));
        let size = 1 + inside.count();
        let to = bench.beside(row, part, column);
        bench.carry(&bench.row(object, TREE), to);
        let line = bench.line();
        bench.let_go(to);
        let after = bench.rows(TREE);
        let Some((gap, _)) = line else {
            assert_eq!(after, before, "{object}, {row}, {part:?}");
            without_line += 1;
            continue;
        };
        let place = after.iter().position(|row| row == object).unwrap();
        let expected = if from < gap { gap - size } else { gap };
        assert_eq!(place, expected, "{object}, {row}, {part:?}: {after:?}");
        count += 1;
    }
    assert!(count >= 9, "{count}, {without_line}");
}

#[test]
fn an_entry_that_stays_where_it_is_changes_nothing() {
    let (bench, file) = with_entries();
    let before = std::fs::read(&file).unwrap();
    for (gap, is_above) in [(1, true), (1, false), (2, true), (2, false)] {
        let to = bench.at_gap(gap, is_above);
        bench.carry(&bench.row("Bravo", LIST), to);
        assert_eq!(bench.line_in_list(), None, "{gap}, {is_above}");
        bench.let_go(to);
    }
    // At the ends of the group the keys do nothing.
    bench.key_with(Key::Alt, Key::UpArrow);
    assert_eq!(bench.rows(LIST), ["Bravo", "Delta", "Alpha", "Charlie"]);
    let moved = std::fs::read(&file).unwrap();
    assert_ne!(moved, before);
    bench.key_with(Key::Alt, Key::UpArrow);
    assert_eq!(bench.rows(LIST), ["Bravo", "Delta", "Alpha", "Charlie"]);
    assert_eq!(std::fs::read(&file).unwrap(), moved);
}

#[test]
fn nothing_falls_beside_an_entry_that_has_moved_away() {
    let (bench, file) = with_entries();
    let to = bench.at_gap(3, true);
    bench.carry(&bench.row("Delta", LIST), to);
    assert_eq!(bench.line_in_list(), Some(3));
    // While the mouse is still, another entry comes between it and "Alpha".
    let browser = bench.window.global::<Browser>();
    browser.invoke_select_entry(3);
    browser.invoke_shift_entry(-1, false);
    bench.let_go(to);
    assert_eq!(inside(&file, "Shops"), "Delta Bravo Charlie Alpha");
}

#[test]
fn an_entry_of_the_tree_falls_in_the_list_as_well() {
    let (bench, file) = with_entries();
    let from = bench.row("Charlie", TREE);
    // The press on the row has shown its group in the list.
    let to = bench.at_gap(1, false);
    bench.carry(&from, to);
    assert_eq!(bench.line_in_list(), Some(1));
    bench.let_go(to);
    assert_eq!(inside(&file, "Shops"), "Delta Charlie Bravo Alpha");
    // An entry of another group is not in the list.
    bench.select_in_tree("Shops");
    bench.drag_to(&bench.row("Delta", LIST), bench.beside("Bank", Middle, 1));
    assert_eq!(inside(&file, "Bank"), "Yankee Papa Delta");
}

#[test]
fn a_column_sorts_and_the_third_click_leads_back() {
    let (bench, file) = with_entries();
    let arrow = |bench: &Bench| {
        let browser = bench.window.global::<Browser>();
        (!browser.get_own_order()).then(|| browser.get_descending())
    };
    assert_eq!(arrow(&bench), None);
    let sorted = ["Alpha", "Bravo", "Charlie", "Delta"];
    let title = |bench: &Bench| bench.press("Sort by Title");
    title(&bench);
    assert_eq!(
        (bench.rows(LIST), arrow(&bench)),
        (sorted.map(String::from).to_vec(), Some(false))
    );
    // The tree keeps the own order.
    assert_eq!(bench.entries_of_shops(), SHOPS);
    title(&bench);
    assert_eq!(bench.rows(LIST), ["Delta", "Charlie", "Bravo", "Alpha"]);
    assert_eq!(arrow(&bench), Some(true));
    // Now there is no place that the user could choose.
    let before = std::fs::read(&file).unwrap();
    assert!(!bench.can_order());
    let to = bench.at_gap(1, false);
    bench.carry(&bench.row("Alpha", LIST), to);
    assert_eq!(bench.line_in_list(), None);
    bench.let_go(to);
    bench.key_with(Key::Alt, Key::UpArrow);
    assert_eq!(std::fs::read(&file).unwrap(), before);
    // To another group it goes as before.
    bench.drag(&bench.row("Alpha", LIST), "Bank");
    assert_eq!(inside(&file, "Bank"), "Yankee Papa Alpha");
    bench.select_in_tree("Shops");
    title(&bench);
    assert_eq!(
        (bench.rows(LIST), arrow(&bench)),
        (
            ["Delta", "Bravo", "Charlie"].map(String::from).to_vec(),
            None
        )
    );
    assert!(bench.can_order());
}

/// The arrow beside the title of a column says how the list is sorted.
#[test]
fn only_a_sorted_column_has_an_arrow() {
    let (bench, _) = with_entries();
    let arrows = |bench: &Bench| {
        bench.redraw();
        let titles = ElementHandle::find_by_element_type_name(&bench.window, "ColumnTitle");
        let icons = |title: &ElementHandle| {
            let icons = title.query_descendants().match_type_name("Icon");
            icons.find_all().len()
        };
        titles.map(|title| icons(&title)).collect::<Vec<_>>()
    };
    assert_eq!(arrows(&bench), [0, 0, 0]);
    for expected in [[0, 0, 1], [0, 0, 1], [0, 0, 0]] {
        bench.press("Sort by Modified");
        assert_eq!(arrows(&bench), expected);
    }
}

#[test]
fn what_does_not_show_one_group_has_no_order_of_its_own() {
    let (bench, file) = with_entries();
    bench.enter("Search", "a");
    let matches = bench.rows(LIST);
    assert!(matches.len() > 3 && !bench.can_order(), "{matches:?}");
    let before = std::fs::read(&file).unwrap();
    let to = bench.at_gap(0, false);
    bench.carry(&bench.row(&matches[2], LIST), to);
    assert_eq!(bench.line_in_list(), None);
    bench.let_go(to);
    bench.key_with(Key::Alt, Key::UpArrow);
    assert_eq!(std::fs::read(&file).unwrap(), before);
    assert_eq!(bench.rows(LIST), matches);
    // The filters as well.
    bench.press("Expired");
    assert!(!bench.can_order());
    bench.press("Attachments");
    assert!(!bench.can_order());
    bench.select_in_tree("Shops");
    assert!(bench.can_order());
}

#[test]
fn the_recycle_bin_and_a_database_to_look_at_have_no_order() {
    let (bench, file) = with_entries();
    for title in ["Delta", "Bravo"] {
        bench.select(title);
        bench.run(Command::DeleteEntry);
    }
    bench.select_in_tree("Recycle bin");
    bench.toggle("Recycle bin");
    assert_eq!(bench.rows(LIST), ["Delta", "Bravo"]);
    assert!(!bench.can_order());
    let before = std::fs::read(&file).unwrap();
    bench.select("Bravo");
    bench.key_with(Key::Alt, Key::UpArrow);
    bench.drag_to(&bench.row("Bravo", LIST), bench.at_gap(0, false));
    bench.click_at(&bench.row("Bravo", TREE), 1);
    bench.key_with(Key::Alt, Key::UpArrow);
    bench.drag_to(&bench.row("Bravo", TREE), bench.beside("Delta", Upper, 2));
    assert_eq!(std::fs::read(&file).unwrap(), before);
    drop(bench);

    std::thread::spawn(|| {
        let (bench, file) = open_to_look_at();
        let before = std::fs::read(&file).unwrap();
        bench.select_in_tree("Books");
        assert!(!bench.can_order());
        bench.key_with(Key::Alt, Key::UpArrow);
        assert_eq!(std::fs::read(&file).unwrap(), before);
    })
    .join()
    .unwrap();
}

#[test]
fn alt_with_an_arrow_moves_the_selected_entry() {
    let (bench, file) = with_entries();
    bench.click_at(&bench.row("Bravo", LIST), 1);
    bench.key_with(Key::Alt, Key::DownArrow);
    assert_eq!(inside(&file, "Shops"), "Delta Alpha Bravo Charlie");
    bench.key_with(Key::Alt, Key::DownArrow);
    assert_eq!(bench.rows(LIST), ["Delta", "Alpha", "Charlie", "Bravo"]);
    assert_eq!(bench.marked(LIST).as_deref(), Some("Bravo"));
    // In the tree the same, also while the list is sorted by a column.
    bench.press("Sort by Title");
    bench.click_at(&bench.row("Charlie", TREE), 1);
    bench.key_with(Key::Alt, Key::UpArrow);
    bench.key_with(Key::Alt, Key::UpArrow);
    assert_eq!(
        bench.entries_of_shops(),
        ["Charlie", "Delta", "Alpha", "Bravo"]
    );
    assert_eq!(bench.marked(TREE).as_deref(), Some("Charlie"));
    assert_eq!(inside(&file, "Shops"), "Charlie Delta Alpha Bravo");
    // A group stays, and an entry that only its closed group stands for.
    let before = std::fs::read(&file).unwrap();
    bench.click_at(&bench.row("Bank", TREE), 1);
    bench.key_with(Key::Alt, Key::UpArrow);
    bench.click_at(&bench.row("Delta", TREE), 1);
    bench.toggle("Shops");
    bench.key_with(Key::Alt, Key::DownArrow);
    assert_eq!(std::fs::read(&file).unwrap(), before);
}

#[test]
fn the_tree_can_be_sorted_by_title_for_good() {
    let (bench, file) = with_entries();
    let switch = |bench: &Bench| {
        bench.run(Command::Preferences);
        bench.open_section("Appearance");
        bench.switch("Sort the tree by title");
        bench.press("Done");
    };
    switch(&bench);
    let sorted = [
        "Example", "Bank", "Papa", "Yankee", "Shops", "Alpha", "Bravo", "Charlie", "Delta",
    ];
    assert_eq!(bench.rows(TREE), sorted);
    // The dialog in which a group is chosen has the same order.
    bench.select_in_tree("Papa");
    bench.run(Command::MoveEntry);
    let groups = bench.window.global::<TargetGroup>().get_groups();
    let groups: Vec<String> = groups.iter().map(|row| row.title.into()).collect();
    assert_eq!(groups, ["Example", "Bank", "Shops"]);
    bench.press("Cancel");
    bench.select_in_tree("Shops");
    // Within a group there is no place to choose.
    let before = std::fs::read(&file).unwrap();
    let to = bench.beside("Alpha", Upper, 2);
    bench.carry(&bench.row("Delta", TREE), to);
    assert_eq!(bench.line(), None);
    bench.let_go(to);
    bench.key_with(Key::Alt, Key::UpArrow);
    assert_eq!(std::fs::read(&file).unwrap(), before);
    // Into another one the line shows the place that the title leads to, and the
    // file has the entry at the end.
    let to = bench.beside("Alpha", Upper, 2);
    bench.carry(&bench.row("Papa", TREE), to);
    assert_eq!(bench.line(), Some((9, 2)));
    bench.let_go(to);
    assert_eq!(bench.rows(TREE).last().map(String::as_str), Some("Papa"));
    assert_eq!(inside(&file, "Shops"), "Delta Bravo Alpha Charlie Papa");
    // The list has its own order, and the user can change it.
    assert!(bench.can_order());
    let folder = std::sync::Arc::clone(&bench.folder);
    drop(bench);
    start_again(&folder, move |bench| {
        bench.desk.borrow_mut().open_at_start(file);
        bench.settle();
        bench.unlock();
        assert_eq!(bench.rows(TREE)[1], "Bank");
        switch(bench);
        assert_eq!(bench.rows(TREE)[1..4], ["Shops", "Delta", "Bravo"]);
    });
}

#[test]
fn a_new_entry_comes_to_the_end_and_a_phone_shows_the_same_order() {
    let (bench, file) = with_entries();
    bench.add_entry("Aaa");
    let titles = ["Delta", "Bravo", "Alpha", "Charlie", "Aaa"];
    assert_eq!(bench.rows(LIST), titles);
    assert_eq!(inside(&file, "Shops"), titles.join(" "));
    bench.resize(PHONE);
    let rows = bench.rows(TREE);
    if let Some(first) = rows.iter().position(|row| row == "Delta") {
        assert_eq!(rows[first..first + 5], titles);
    } else {
        // The page of the new entry covers the tree.
        assert!(bench.go_back());
        assert_eq!(bench.rows(TREE)[2..7], titles);
    }
}

/// The rows go on below the mouse, up to the last place.
#[test]
fn at_the_edge_the_list_rolls() {
    let (bench, file) = open_filled_on_shelf(Vec::new(), |database, now| {
        let root = database.root.uuid;
        for number in 0..30 {
            let title = format!("Entry {number:02}");
            let usual = sample::usual(&title, "", "", 0);
            let entry = sample::entry(database, root, &usual, now, |_| Ok(()))?;
            assert!(edit::move_to(database, entry, root, None, now) == Ok(false));
        }
        Ok(())
    });
    let mut lists = ElementHandle::find_by_element_type_name(&bench.window, "EntryList");
    let list = lists.next().unwrap();
    let (corner, size) = (list.absolute_position(), list.size());
    let to = LogicalPosition::new(corner.x + 200.0, corner.y + size.height - 4.0);
    assert!(!bench.rows(LIST).contains(&"Entry 29".to_owned()));
    bench.carry(&bench.row("Entry 01", LIST), to);
    for _ in 0..200 {
        bench.redraw();
    }
    assert!(bench.rows(LIST).contains(&"Entry 29".to_owned()));
    assert_eq!(bench.line_in_list(), Some(30));
    bench.let_go(to);
    let names = inside(&file, "Example");
    assert!(names.ends_with("Entry 29 Entry 01"), "{names}");
    assert_eq!(bench.marked(LIST).as_deref(), Some("Entry 01"));
}
