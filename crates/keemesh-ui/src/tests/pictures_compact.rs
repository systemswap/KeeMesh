//! Pictures of the compact layout for people to look at (UI-02), made in the
//! same way as those of the wide one.

use std::path::Path;

use slint::ComponentHandle;

use super::{
    bench::TREE,
    fingers::{PHONE, SMALLEST},
    pictures::{Tour, take},
};
use crate::generated::{Browser, Command};

/// The list, its menus and the page of an entry.
fn browsing(out: &Path, is_german: bool, is_dark: bool) {
    let tour = Tour::new(out, is_german, is_dark, &[]);
    let bench = &tour.bench;
    bench.resize(PHONE);
    tour.open_family();
    tour.picture("k10-unlock");
    bench.unlock();
    tour.picture("k11-list");
    let money = tour.name("Money", "Geld");
    bench.select_in_tree(money);
    bench.toggle(money);
    tour.picture("k12-list-open");
    bench.press("New");
    tour.picture("k13-menu-new");
    bench.go_back();
    bench.press("Menu");
    tour.picture("k14-menu");
    bench.go_back();
    bench.hold(&bench.row(money, TREE));
    tour.picture("k15-menu-of-group");
    bench.go_back();
    let bank = tour.name("Example Bank", "Beispielbank");
    bench.hold(&bench.row(bank, TREE));
    tour.picture("k16-menu-of-entry");
    bench.go_back();
    bench.tap(&bench.row(bank, TREE));
    tour.picture("k17-entry");
    bench.press("Menu");
    tour.picture("k18-entry-menu");
    bench.go_back();
    bench.run(Command::CopyPassword);
    bench.swipe(-1000.0);
    tour.picture("k19-entry-end");
    bench.go_back();
    bench.resize(SMALLEST);
    bench.swipe(1000.0);
    tour.picture("k20-list-smallest");
    bench.tap(&bench.row(tour.name("Credit card", "Kreditkarte"), TREE));
    tour.picture("k21-entry-expired-smallest");
}

/// Searching, the filters and more than one database.
fn searching(out: &Path, is_german: bool, is_dark: bool) {
    let tour = Tour::new(out, is_german, is_dark, &[]);
    let bench = &tour.bench;
    bench.resize(PHONE);
    tour.picture("k30-start-empty");
    tour.open_family();
    bench.unlock();
    bench.run(Command::Search);
    tour.picture("k31-search-empty");
    bench.type_text("example");
    tour.picture("k32-search");
    bench.resize(SMALLEST);
    tour.picture("k33-search-smallest");
    bench.resize(PHONE);
    bench.press("Expired");
    tour.picture("k34-expired");
    bench.press("Attachments");
    tour.picture("k35-with-attachments");
    bench.enter("Search", tour.name("nothing like it", "gibt es nicht"));
    tour.picture("k36-search-nothing");
    bench.go_back();
    bench.run(Command::StartPage);
    tour.picture("k37-start");
    bench.create_database(tour.name("Travel", "Reise"));
    tour.picture("k38-list-empty");
    bench.press(tour.name("Travel", "Reise"));
    tour.picture("k39-databases");
}

/// The wide layout where it begins (UI-02).
fn border(out: &Path, is_german: bool, is_dark: bool) {
    let tour = Tour::new(out, is_german, is_dark, &[]);
    let bench = &tour.bench;
    tour.open_family();
    bench.unlock();
    bench.select(tour.name("Money", "Geld"));
    bench.select(tour.name("Example Bank", "Beispielbank"));
    bench.resize((600, 720));
    tour.picture("k50-wide-600");
    bench.window.global::<Browser>().set_tree_width(339.0);
    bench.redraw();
    tour.picture("k51-wide-600-widest-tree");
    bench.press("Edit");
    tour.picture("k52-wide-600-editor");
    bench.press("Cancel");
    bench.run(Command::History);
    tour.picture("k53-wide-600-history");
    bench.press("Back");
    bench.run(Command::Preferences);
    tour.picture("k54-wide-600-settings");
}

#[test]
#[ignore = "makes pictures for people to look at"]
fn pictures_of_the_compact_layout() {
    take(&[browsing, searching, border]);
}
