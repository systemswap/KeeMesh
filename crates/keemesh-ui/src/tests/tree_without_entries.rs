//! The tree with the groups alone (UI-15). The list beside it has the entries.

use std::path::PathBuf;

use super::{
    bench::{Bench, LIST, TREE, open_filled_on_shelf, start_again},
    dragging::Part::{Lower, Upper},
    sample,
};
use crate::generated::Command;

/// Two groups with an entry each, a group inside the first one, and an entry at
/// the top.
fn with_groups_alone() -> (Bench, PathBuf) {
    let (bench, file) = open_filled_on_shelf(Vec::new(), |database, now| {
        let root = database.root.uuid;
        let bank = sample::group(database, root, "Bank", 66, now)?;
        let home = sample::group(database, root, "Home", 60, now)?;
        let cards = sample::group(database, bank, "Cards", 66, now)?;
        for (group, title) in [
            (bank, "Account"),
            (cards, "Credit card"),
            (home, "Heating"),
            (root, "Mail"),
        ] {
            let usual = sample::usual(title, "somebody", "", 0);
            sample::entry(database, group, &usual, now, |_| Ok(()))?;
        }
        Ok(())
    });
    switch(&bench);
    (bench, file)
}

fn switch(bench: &Bench) {
    bench.run(Command::Preferences);
    bench.open_section("Appearance");
    bench.switch("Show entries in the tree");
    bench.press("Done");
}

const GROUPS: [&str; 4] = ["Example", "Bank", "Cards", "Home"];

#[test]
fn only_the_list_has_the_entries_for_good() {
    let (bench, file) = with_groups_alone();
    assert_eq!(bench.rows(TREE), GROUPS);
    bench.select_in_tree("Bank");
    assert_eq!(bench.rows(LIST), ["Account"]);
    // A group with entries but without groups has nothing to open.
    bench.select_in_tree("Home");
    assert_eq!(bench.rows(LIST), ["Heating"]);
    let folder = std::sync::Arc::clone(&bench.folder);
    drop(bench);
    start_again(&folder, move |bench| {
        bench.desk.borrow_mut().open_at_start(file);
        bench.settle();
        bench.unlock();
        assert_eq!(bench.rows(TREE), GROUPS);
        switch(bench);
        assert_eq!(bench.rows(TREE).len(), 8);
    });
}

#[test]
fn the_group_stands_for_its_entry() {
    let (bench, _) = with_groups_alone();
    bench.select_in_tree("Bank");
    bench.toggle("Bank");
    bench.select("Account");
    assert_eq!(bench.marked(TREE).as_deref(), Some("Bank"));
    assert_eq!(bench.marked(LIST).as_deref(), Some("Account"));
    // A new entry and one that is found do not open their group either.
    bench.add_entry("Bakery");
    assert_eq!(bench.rows(TREE), ["Example", "Bank", "Home"]);
    assert_eq!(bench.marked(TREE).as_deref(), Some("Bank"));
    assert_eq!(bench.rows(LIST), ["Account", "Bakery"]);
}

#[test]
fn an_entry_of_the_list_is_dragged_onto_a_group() {
    let (bench, file) = with_groups_alone();
    for (group, part) in [("Home", Upper), ("Cards", Lower), ("Home", Lower)] {
        assert_eq!(bench.rows(LIST), ["Mail"]);
        let to = bench.beside(group, part, 3);
        bench.carry(&bench.row("Mail", LIST), to);
        assert_eq!(bench.line(), None, "{group}");
        bench.let_go(to);
        assert_eq!(bench.marked(TREE).as_deref(), Some(group));
        bench.select_in_tree(group);
        bench.drag(&bench.row("Mail", LIST), "Example");
        bench.select_in_tree("Example");
    }
    bench.drag(&bench.row("Mail", LIST), "Home");
    sample::read(&file, |database| {
        assert_eq!(database.root.entries.len(), 0);
        assert_eq!(database.root.groups[1].entries.len(), 2);
    });
}
