//! Groups and entries are dragged with the mouse (UI-15). A line in the tree
//! shows where they fall.

use std::path::{Path, PathBuf};

use i_slint_backend_testing::ElementHandle;
use keemesh_core::model::{Database, Group};
use slint::{
    ComponentHandle, LogicalPosition, Model,
    platform::{PointerEventButton, WindowEvent},
};

use super::{
    bench::{Bench, LIST, TREE, open_filled_on_shelf, open_to_look_at},
    sample,
};
use crate::generated::{Browser, Metrics, Preferences, Shell, ThemeChoice, Topic};

/// Where in a row the mouse is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    Upper,
    Middle,
    Lower,
}
use Part::{Lower, Middle, Upper};

fn middle(element: &ElementHandle) -> LogicalPosition {
    let (corner, size) = (element.absolute_position(), element.size());
    LogicalPosition::new(corner.x + size.width / 2.0, corner.y + size.height / 2.0)
}

impl Bench {
    /// Half an icon of the tree.
    fn half_icon(&self) -> f32 {
        self.window.global::<Metrics>().get_icon() / 2.0
    }

    /// From the left edge of the tree to the middle of the icons of a level.
    #[allow(clippy::cast_precision_loss)]
    fn column(&self, level: usize) -> f32 {
        let arrow = self.window.global::<Metrics>().get_icon_small();
        12.0 + arrow + 6.0 + self.half_icon() + 16.0 * level as f32
    }

    /// A place on a row of the tree, at the indentation of a level.
    #[track_caller]
    pub(super) fn beside(&self, row: &str, part: Part, level: usize) -> LogicalPosition {
        let row = self.row(row, TREE);
        let (corner, height) = (row.absolute_position(), row.size().height);
        let part = match part {
            Upper => 0.1,
            Middle => 0.5,
            Lower => 0.9,
        };
        LogicalPosition::new(corner.x + self.column(level), corner.y + height * part)
    }

    /// Takes a row and holds it at another place.
    pub(super) fn carry(&self, from: &ElementHandle, to: LogicalPosition) {
        let from = middle(from);
        self.send(WindowEvent::PointerMoved { position: from });
        self.send(WindowEvent::PointerPressed {
            position: from,
            button: PointerEventButton::Left,
        });
        for step in 1..=10_u8 {
            let part = f32::from(step) / 10.0;
            let position = LogicalPosition::new(
                from.x + (to.x - from.x) * part,
                from.y + (to.y - from.y) * part,
            );
            self.send(WindowEvent::PointerMoved { position });
            self.redraw();
        }
    }

    pub(super) fn let_go(&self, position: LogicalPosition) {
        self.send(WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Left,
        });
        self.window
            .window()
            .dispatch_event(WindowEvent::PointerExited);
        self.settle();
    }

    /// Drags a row to a place of the tree.
    pub(super) fn drag_to(&self, from: &ElementHandle, to: LogicalPosition) {
        self.carry(from, to);
        self.let_go(to);
    }

    /// Drags a row onto a group of the tree.
    #[track_caller]
    pub(super) fn drag(&self, from: &ElementHandle, group: &str) {
        self.drag_to(from, middle(&self.row(group, TREE)));
    }

    /// The gap at which the line is, as the number of rows above it, and the
    /// level of its beginning.
    pub(super) fn line(&self) -> Option<(usize, usize)> {
        let mut lines = ElementHandle::find_by_element_type_name(&self.window, "DropLine");
        let line = lines.next()?;
        assert!(lines.next().is_none(), "one line");
        let first = self.row("Example", TREE);
        let (row, height) = (first.absolute_position(), first.size().height);
        let gap = (line.absolute_position().y + line.size().height / 2.0 - row.y) / height;
        let start = line.absolute_position().x - row.x;
        let middle = start + self.half_icon();
        let level = (0..9).find(|&level| (middle - self.column(level)).abs() < 0.1);
        let gap = (0..99_u8).find(|&number| (f32::from(number) - gap).abs() < 0.01);
        Some((usize::from(gap.unwrap()), level.unwrap()))
    }
}

/// The rows, all of them open:
///
/// ```text
///  0 Example
///  1   Shops
///  2     Online
///  3       Auction
///  4     Garden
///  5     Books
///  6   Bank
///  7     Cards
///  8       Credit
///  9   Club
/// 10   Zoo
/// 11   Mail
/// ```
pub(super) fn with_groups() -> (Bench, PathBuf) {
    let opened = open_filled_on_shelf(Vec::new(), |database, now| {
        let root = database.root.uuid;
        let shops = sample::group(database, root, "Shops", 1, now)?;
        let online = sample::group(database, shops, "Online", 1, now)?;
        let bank = sample::group(database, root, "Bank", 1, now)?;
        let cards = sample::group(database, bank, "Cards", 1, now)?;
        sample::group(database, root, "Club", 1, now)?;
        for (group, title) in [
            (root, "Zoo"),
            (root, "Mail"),
            (shops, "Garden"),
            (shops, "Books"),
            (online, "Auction"),
            (cards, "Credit"),
        ] {
            let usual = sample::usual(title, title, "", 0);
            sample::entry(database, group, &usual, now, |_| Ok(()))?;
        }
        Ok(())
    });
    assert_eq!(opened.0.rows(TREE).len(), 12);
    opened
}

fn members(group: &Group) -> String {
    let mut names: Vec<&str> = group.groups.iter().map(Group::name).collect();
    names.extend(group.entries.iter().map(|entry| entry.current.title()));
    names.join(" ")
}

/// What is in the group with this name, in the order of the file.
pub(super) fn inside(file: &Path, name: &str) -> String {
    let look = |database: &Database| {
        let mut groups = database.groups();
        groups.find(|group| group.name() == name).map(members)
    };
    sample::read(file, look).unwrap()
}

fn takes_an_entry_one_level_higher(text_size: i32) {
    let (bench, file) = with_groups();
    bench.enlarge(text_size);
    // At the lower edge of the last row of a group, farther to the left.
    let to = bench.beside("Auction", Lower, 2);
    bench.carry(&bench.row("Auction", TREE), to);
    assert_eq!(bench.line(), Some((4, 2)), "{text_size}");
    bench.let_go(to);
    assert_eq!(bench.line(), None);
    assert_eq!(inside(&file, "Online"), "");
    assert_eq!(inside(&file, "Shops"), "Online Auction Garden Books");
    // It is marked, where the line has been.
    assert_eq!(bench.marked(TREE).as_deref(), Some("Auction"));
    assert_eq!(bench.marked(LIST).as_deref(), Some("Auction"));
    assert_eq!(bench.rows(TREE)[2..5], ["Online", "Auction", "Garden"]);
}

#[test]
fn an_entry_goes_one_level_higher() {
    super::fitting::with_text_sizes(takes_an_entry_one_level_higher);
}

#[test]
fn a_group_goes_one_level_higher() {
    let (bench, file) = with_groups();
    let to = bench.beside("Club", Upper, 1);
    bench.carry(&bench.row("Cards", TREE), to);
    assert_eq!(bench.line(), Some((9, 1)));
    bench.let_go(to);
    assert_eq!(inside(&file, "Bank"), "");
    assert_eq!(inside(&file, "Example"), "Shops Bank Cards Club Zoo Mail");
    assert_eq!(bench.marked(TREE).as_deref(), Some("Cards"));
}

#[test]
fn an_entry_falls_between_two_groups_of_the_topmost_level() {
    let (bench, file) = with_groups();
    bench.toggle("Bank");
    // Below the upper group and above the lower one is the same gap.
    for (row, part) in [("Bank", Lower), ("Club", Upper)] {
        bench.carry(&bench.row("Auction", TREE), bench.beside(row, part, 5));
        // Entries come behind all groups, and this one behind the others.
        assert_eq!(bench.line(), Some((10, 1)), "{row}");
        // Back again, where nothing falls.
        let back = bench.beside("Auction", Middle, 3);
        bench.send(WindowEvent::PointerMoved { position: back });
        assert_eq!(bench.line(), None);
        bench.let_go(back);
        assert_eq!(inside(&file, "Online"), "Auction");
    }
    bench.drag_to(&bench.row("Auction", TREE), bench.beside("Bank", Lower, 5));
    assert_eq!(inside(&file, "Example"), "Shops Bank Club Zoo Mail Auction");
    assert_eq!(bench.marked(TREE).as_deref(), Some("Auction"));
    assert_eq!(bench.rows(TREE)[6..], ["Club", "Zoo", "Mail", "Auction"]);
}

#[test]
fn something_goes_up_to_the_topmost_group() {
    let (bench, file) = with_groups();
    bench.drag(&bench.row("Auction", TREE), "Example");
    assert_eq!(inside(&file, "Example"), "Shops Bank Club Zoo Mail Auction");
    // Before all other groups, at the lower edge of the topmost one.
    let to = bench.beside("Example", Lower, 0);
    bench.carry(&bench.row("Cards", TREE), to);
    assert_eq!(bench.line(), Some((1, 1)));
    bench.let_go(to);
    let names = "Cards Shops Bank Club Zoo Mail Auction";
    assert_eq!(inside(&file, "Example"), names);
    // Below the last row.
    let mut to = bench.beside("Auction", Lower, 4);
    to.y += 60.0;
    bench.carry(&bench.row("Garden", TREE), to);
    assert_eq!(bench.line(), Some((12, 1)));
    bench.let_go(to);
    assert_eq!(inside(&file, "Example"), format!("{names} Garden"));
}

#[test]
fn groups_change_their_order() {
    let (bench, file) = with_groups();
    let to = bench.beside("Shops", Upper, 1);
    bench.carry(&bench.row("Club", TREE), to);
    assert_eq!(bench.line(), Some((1, 1)));
    bench.let_go(to);
    assert_eq!(inside(&file, "Example"), "Club Shops Bank Zoo Mail");
    // Behind a group that is open: at the end of what is in it.
    bench.drag_to(&bench.row("Club", TREE), bench.beside("Books", Lower, 1));
    assert_eq!(inside(&file, "Example"), "Shops Club Bank Zoo Mail");
    assert_eq!(bench.marked(TREE).as_deref(), Some("Club"));
}

#[test]
fn nothing_happens_where_nothing_can_fall() {
    let (bench, file) = with_groups();
    let before = std::fs::read(&file).unwrap();
    let places = [
        // Into itself.
        ("Shops", "Shops", Middle, 1),
        ("Shops", "Online", Middle, 1),
        ("Shops", "Books", Middle, 1),
        ("Shops", "Garden", Lower, 2),
        // Where it is.
        ("Shops", "Books", Lower, 1),
        ("Shops", "Example", Lower, 1),
        ("Bank", "Bank", Upper, 1),
        ("Bank", "Example", Middle, 1),
        ("Auction", "Online", Middle, 1),
        ("Auction", "Auction", Lower, 3),
        ("Zoo", "Club", Lower, 1),
        ("Zoo", "Mail", Upper, 1),
        ("Mail", "Zoo", Lower, 1),
        ("Mail", "Mail", Lower, 1),
        // The topmost group.
        ("Example", "Club", Middle, 1),
        ("Example", "Zoo", Lower, 1),
    ];
    for (object, row, part, level) in places {
        let to = bench.beside(row, part, level);
        bench.carry(&bench.row(object, TREE), to);
        assert_eq!(bench.line(), None, "{object}, {row}, {part:?}");
        bench.let_go(to);
    }
    // No error either, and not even a save.
    let notices = bench.window.global::<Shell>().get_notices();
    assert_eq!(notices.iter().count(), 0);
    assert_eq!(std::fs::read(&file).unwrap(), before);
}

#[test]
fn an_entry_of_the_list_follows_the_same_rules() {
    let (bench, file) = with_groups();
    let to = bench.beside("Credit", Lower, 2);
    bench.carry(&bench.row("Mail", LIST), to);
    assert_eq!(bench.line(), Some((9, 2)));
    bench.let_go(to);
    assert_eq!(inside(&file, "Bank"), "Cards Mail");
    assert_eq!(bench.marked(TREE).as_deref(), Some("Mail"));
    assert_eq!(bench.marked(LIST).as_deref(), Some("Mail"));
    // The matches of a search stay in the list.
    bench.enter("Search", "o");
    let matches = bench.rows(LIST);
    assert!(matches.len() > 1, "{matches:?}");
    bench.drag_to(&bench.row("Zoo", LIST), bench.beside("Books", Middle, 1));
    assert_eq!(inside(&file, "Shops"), "Online Garden Books Zoo");
    assert_eq!(bench.rows(LIST).len(), matches.len());
    assert_eq!(bench.marked(TREE).as_deref(), Some("Zoo"));
}

#[test]
fn a_group_that_is_closed_shows_what_has_fallen_into_it() {
    let (bench, file) = with_groups();
    bench.toggle("Bank");
    bench.drag(&bench.row("Zoo", TREE), "Bank");
    assert_eq!(inside(&file, "Bank"), "Cards Zoo");
    assert_eq!(bench.marked(TREE).as_deref(), Some("Zoo"));
}

#[test]
fn a_closed_group_opens_below_the_mouse() {
    let (bench, file) = with_groups();
    bench.toggle("Bank");
    let rest = |part| {
        bench.carry(&bench.row("Garden", TREE), bench.beside("Bank", part, 1));
        // Longer than it takes until a group opens.
        bench.rest(1_000);
        bench.settle();
        bench.rows(TREE).contains(&"Cards".to_owned())
    };
    // Beside the group is not on it.
    assert!(!rest(Lower));
    assert_eq!(bench.line(), Some((10, 1)));
    bench.let_go(bench.beside("Bank", Lower, 1));
    assert!(rest(Middle));
    let to = bench.beside("Cards", Middle, 1);
    bench.send(WindowEvent::PointerMoved { position: to });
    bench.let_go(to);
    assert_eq!(inside(&file, "Cards"), "Credit Garden");
}

#[test]
fn nothing_falls_where_the_line_has_not_been() {
    let (bench, file) = with_groups();
    let to = bench.beside("Club", Upper, 1);
    bench.carry(&bench.row("Auction", TREE), to);
    assert_eq!(bench.line(), Some((12, 1)));
    // The rows below the mouse change while it is still.
    bench.toggle("Shops");
    bench.let_go(to);
    assert_eq!(inside(&file, "Online"), "Auction");
    assert_eq!(inside(&file, "Example"), "Shops Bank Club Zoo Mail");
}

#[test]
fn at_the_edge_the_tree_rolls_and_the_line_stays_below_the_mouse() {
    let (bench, file) = open_filled_on_shelf(Vec::new(), |database, now| {
        let root = database.root.uuid;
        for number in 0..40 {
            sample::group(database, root, &format!("Group {number:02}"), 1, now)?;
        }
        let inner = database.root.groups[0].uuid;
        sample::group(database, inner, "Inner", 1, now)?;
        Ok(())
    });
    let tree = ElementHandle::find_by_element_type_name(&bench.window, "TreeList");
    let tree = tree.last().unwrap();
    let bottom = tree.absolute_position().y + tree.size().height;
    let to = LogicalPosition::new(tree.absolute_position().x + bench.column(1), bottom - 4.0);
    let first = bench.rows(TREE);
    assert!(!first.contains(&"Group 39".to_owned()));
    bench.carry(&bench.row("Inner", TREE), to);
    for _ in 0..200 {
        bench.redraw();
    }
    assert!(bench.rows(TREE).contains(&"Group 39".to_owned()));
    let line = ElementHandle::find_by_element_type_name(&bench.window, "DropLine").next();
    let line = line.unwrap().absolute_position().y;
    assert!((line - to.y).abs() < 28.0, "{line} {}", to.y);
    bench.let_go(to);
    let names = inside(&file, "Example");
    assert!(names.ends_with("Group 39 Inner"), "{names}");
    assert_eq!(bench.marked(TREE).as_deref(), Some("Inner"));
}

#[test]
fn what_has_fallen_is_brought_into_view() {
    let (bench, file) = open_filled_on_shelf(Vec::new(), |database, now| {
        let root = database.root.uuid;
        let group = sample::group(database, root, "Few", 1, now)?;
        for number in 0..60 {
            let title = format!("Entry {number:02}");
            let usual = sample::usual(&title, "", "", 0);
            sample::entry(database, root, &usual, now, |_| Ok(()))?;
        }
        let usual = sample::usual("Zoo", "", "", 0);
        sample::entry(database, group, &usual, now, |_| Ok(()))?;
        Ok(())
    });
    // The mouse is at the top, and the end of the entries is far below.
    bench.drag(&bench.row("Zoo", TREE), "Example");
    assert!(inside(&file, "Example").ends_with(" Zoo"));
    assert_eq!(bench.marked(TREE).as_deref(), Some("Zoo"));
    assert_eq!(bench.rows(TREE).last().map(String::as_str), Some("Zoo"));
}

#[test]
fn nothing_falls_in_a_database_that_can_only_be_looked_at() {
    let (bench, file) = open_to_look_at();
    let before = std::fs::read(&file).unwrap();
    assert_eq!(bench.rows(TREE), ["Top", "Shops", "Books", "Bank", "Mail"]);
    let to = bench.beside("Mail", Upper, 1);
    bench.carry(&bench.row("Books", TREE), to);
    assert_eq!(bench.line(), None);
    let browser = bench.window.global::<Browser>();
    assert_eq!(browser.get_dragged_name(), "Books");
    assert_eq!(browser.invoke_mark_drop(3, 0.5, 1).group, -1);
    bench.let_go(to);
    let notices = bench.window.global::<Shell>().get_notices();
    assert!(
        notices
            .iter()
            .all(|notice| notice.topic != Topic::ActionFailed)
    );
    assert_eq!(std::fs::read(&file).unwrap(), before);
}

/// Leaves pictures of the line in the folder that the environment names.
#[test]
#[ignore = "makes pictures for people to look at"]
fn pictures_of_the_line() {
    let out = std::env::var_os("KEEMESH_PICTURES").expect("a folder");
    let (bench, _) = with_groups();
    for (choice, name) in [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")] {
        let preferences = bench.window.global::<Preferences>();
        preferences.invoke_set_theme(choice);
        bench.settle();
        let to = bench.beside("Auction", Lower, 2);
        bench.carry(&bench.row("Mail", TREE), to);
        let file = format!("line-{name}.png");
        bench.stage.save_picture(&Path::new(&out).join(file));
        // Back again, where nothing falls.
        let back = bench.beside("Mail", Middle, 1);
        bench.send(WindowEvent::PointerMoved { position: back });
        bench.let_go(back);
        // In the list, where the entry stays as well.
        let mut to = middle(&bench.row("Mail", LIST));
        to.y += 12.0;
        bench.carry(&bench.row("Zoo", LIST), to);
        let file = format!("line-in-list-{name}.png");
        bench.stage.save_picture(&Path::new(&out).join(file));
        let back = middle(&bench.row("Zoo", LIST));
        bench.send(WindowEvent::PointerMoved { position: back });
        bench.let_go(back);
    }
}
