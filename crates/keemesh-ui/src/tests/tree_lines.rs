//! The fine lines in the tree that show what belongs to a group (UI-15), as
//! they are drawn.

use i_slint_backend_testing::ElementHandle;
use slint::{
    Color, ComponentHandle, LogicalPosition, Model, Rgba8Pixel, SharedPixelBuffer,
    platform::WindowEvent,
};

use super::{
    bench::{Bench, TREE, open_filled_on_shelf, start_again},
    dragging::with_groups,
    fingers::{DESKTOP, PHONE},
    fitting::with_text_sizes,
    sample,
};
use crate::generated::{Browser, Command, Metrics, Theme, TreeRow};

/// What is drawn at the place of a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Piece {
    Fine,
    Strong,
    Nothing,
}
use Piece::{Fine, Nothing, Strong};

/// The rows of the tree that can be seen in full, as they are drawn.
struct Drawn {
    image: SharedPixelBuffer<Rgba8Pixel>,
    rows: Vec<(ElementHandle, TreeRow)>,
    scale: f32,
    /// From the left edge of a row to the line of level 0.
    line: f32,
    fine: Color,
    strong: Color,
}

impl Drawn {
    fn of(bench: &Bench) -> Self {
        bench.redraw();
        let window = &bench.window;
        let mut trees = ElementHandle::find_by_element_type_name(window, "TreeList");
        let tree = trees.next().unwrap();
        let (top, height) = (tree.absolute_position().y, tree.size().height);
        let model = window.global::<Browser>().get_tree();
        let rows = ElementHandle::find_by_element_type_name(window, TREE);
        let rows = rows.filter_map(|row| {
            let (corner, content) = (row.absolute_position().y, row.accessible_item_index()?);
            let is_seen = corner >= top && corner + row.size().height <= top + height;
            let content = model.row_data(content)?;
            is_seen.then_some((row, content))
        });
        let theme = window.global::<Theme>();
        Self {
            rows: rows.collect(),
            image: bench.stage.draw().0,
            scale: window.window().scale_factor(),
            line: 12.0 + window.global::<Metrics>().get_icon_small() * 7.5 / 16.0 - 0.5,
            fine: theme.get_tree_line(),
            strong: theme.get_accent(),
        }
    }

    /// What is at the place of the line of a level, from the upper to the lower
    /// edge of a row.
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    fn pieces(&self, row: &ElementHandle, level: i32) -> Vec<Piece> {
        let pixels = |length: f32| (length * self.scale).round() as usize;
        let (corner, height) = (row.absolute_position(), row.size().height);
        let x = pixels(corner.x) + pixels(self.line + 16.0 * level as f32);
        let piece = |y: usize| {
            let pixel = self.image.as_slice()[y * self.image.width() as usize + x];
            match Color::from_rgb_u8(pixel.r, pixel.g, pixel.b) {
                color if color == self.fine => Fine,
                color if color == self.strong => Strong,
                _ => Nothing,
            }
        };
        (pixels(corner.y)..pixels(corner.y + height))
            .map(piece)
            .collect()
    }
}

impl Bench {
    /// Checks all lines of the tree. Beside the rows `strong`, the group first,
    /// the line of this level stands out.
    #[track_caller]
    fn check_lines(&self, strong: &[&str], strong_level: i32) {
        let drawn = Drawn::of(self);
        assert!(drawn.rows.len() > 3, "{} rows", drawn.rows.len());
        let mut found = 0;
        for (row, content) in &drawn.rows {
            let title = content.title.as_str();
            let expected = |level| {
                let stands_out = level == strong_level && strong.contains(&title);
                if stands_out { Strong } else { Fine }
            };
            for level in 0..content.level.min(5) {
                // From edge to edge, so there is no gap between two rows.
                let mut pieces = drawn.pieces(row, level).into_iter();
                assert!(
                    pieces.all(|piece| piece == expected(level)),
                    "{title}, {level}"
                );
            }
            // The line of the row itself begins below its arrow.
            let own = drawn.pieces(row, content.level);
            let expected = if content.expanded {
                expected(content.level)
            } else {
                Nothing
            };
            assert_eq!(own[own.len() / 4], Nothing, "{title}");
            assert_eq!(own.last(), Some(&expected), "{title}");
            found += usize::from(strong.contains(&title));
        }
        assert_eq!(found > 0, !strong.is_empty(), "something stands out");
    }

    fn has_a_line(&self) -> bool {
        let drawn = Drawn::of(self);
        let mut rows = drawn.rows.iter();
        rows.any(|(row, content)| {
            let mut levels = 0..=content.level.min(4);
            levels.any(|level| {
                let pieces = drawn.pieces(row, level);
                pieces.contains(&Fine) || pieces.contains(&Strong)
            })
        })
    }
}

const SHOPS: [&str; 5] = ["Shops", "Online", "Auction", "Books", "Garden"];

fn the_group_that_is_selected_stands_out(text_size: i32) {
    let (bench, _) = with_groups();
    bench.enlarge(text_size);
    bench.select_in_tree("Shops");
    bench.check_lines(&SHOPS, 1);
    // Not that of the group before it on the same level.
    bench.select_in_tree("Bank");
    bench.check_lines(&["Bank", "Cards", "Credit"], 1);
    // An entry stands for its group, also behind the groups in it.
    bench.select_in_tree("Credit");
    bench.check_lines(&["Cards", "Credit"], 2);
    bench.select_in_tree("Garden");
    bench.check_lines(&SHOPS, 1);
    bench.select_in_tree("Mail");
    let all = bench.rows(TREE);
    bench.check_lines(&all.iter().map(String::as_str).collect::<Vec<_>>(), 0);
    // An empty group has no line, and a closed one neither.
    bench.select_in_tree("Club");
    bench.check_lines(&[], 0);
    bench.select_in_tree("Cards");
    bench.toggle("Cards");
    bench.check_lines(&[], 0);
}

#[test]
fn the_line_of_the_selected_group_stands_out() {
    with_text_sizes(the_group_that_is_selected_stands_out);
}

#[test]
fn a_phone_has_the_same_lines() {
    let (bench, _) = with_groups();
    bench.resize(PHONE);
    bench.check_lines(
        &bench
            .rows(TREE)
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        0,
    );
    // A tap opens and closes a group, so this one is closed and opened again.
    bench.select_in_tree("Shops");
    bench.check_lines(&[], 0);
    bench.select_in_tree("Shops");
    bench.check_lines(&SHOPS, 1);
}

/// The line is there as well when the row of its group has been scrolled away.
#[test]
fn a_line_does_not_need_the_row_of_its_group() {
    let (bench, _) = open_filled_on_shelf(Vec::new(), |database, now| {
        let root = database.root.uuid;
        let group = sample::group(database, root, "Many", 1, now)?;
        for number in 0..40 {
            let title = format!("Entry {number:02}");
            let usual = sample::usual(&title, "", "", 0);
            sample::entry(database, group, &usual, now, |_| Ok(()))?;
        }
        Ok(())
    });
    bench.select_in_tree("Entry 00");
    let mut strong: Vec<String> = (0..40).map(|number| format!("Entry {number:02}")).collect();
    strong.push("Many".into());
    let strong: Vec<&str> = strong.iter().map(String::as_str).collect();
    for _ in 0..8 {
        bench.check_lines(&strong, 1);
        bench.send(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(60.0, 300.0),
            delta_x: 0.0,
            delta_y: -70.0,
        });
        bench.send(WindowEvent::PointerExited);
    }
    let rows = Drawn::of(&bench).rows;
    assert!(rows.iter().all(|(_, row)| row.title != "Many"));
}

/// By how many pixels of the screen the lines reach beyond the lower edges of
/// their rows. It is the same for all of them.
fn overlap(bench: &Bench) -> f32 {
    let window = &bench.window;
    let bottom = |element: &ElementHandle| element.absolute_position().y + element.size().height;
    let rows = ElementHandle::find_by_element_type_name(window, TREE);
    let edges: Vec<f32> = rows.map(|row| bottom(&row)).collect();
    let lines = ElementHandle::find_by_element_type_name(window, "TreeLine");
    let beyond = |line: ElementHandle| {
        let top = line.absolute_position().y;
        let edge = edges.iter().find(|edge| **edge > top).unwrap();
        (bottom(&line) - edge) * window.window().scale_factor()
    };
    let found: Vec<f32> = lines.map(beyond).collect();
    assert!(found.iter().all(|other| (other - found[0]).abs() < 0.01));
    found[0]
}

/// Also where a pixel of the window is not a pixel of the screen, a line lies
/// on whole pixels and has no gaps. An edge between two pixels is drawn half
/// transparent on some screens, so the pieces of a line overlap there.
#[test]
fn a_line_is_sharp_on_every_screen() {
    let (bench, _) = with_groups();
    bench.select_in_tree("Bank");
    for scale in [1.25, 1.5, 1.75, 2.0] {
        bench.stage.resize(bench.window.window(), DESKTOP, scale);
        bench.settle();
        bench.check_lines(&["Bank", "Cards", "Credit"], 1);
        let row = bench.row("Bank", TREE).size().height * scale;
        let expected = if row.fract() == 0.0 { 0.0 } else { 1.0 };
        assert!((overlap(&bench) - expected).abs() < 0.01, "{scale}");
    }
}

#[test]
fn the_lines_can_be_switched_off_for_good() {
    let (bench, path) = with_groups();
    assert!(bench.has_a_line());
    let switch = |bench: &Bench| {
        bench.run(Command::Preferences);
        bench.open_section("Appearance");
        bench.switch("Lines in the tree");
        bench.press("Done");
    };
    switch(&bench);
    assert!(!bench.has_a_line());
    let folder = std::sync::Arc::clone(&bench.folder);
    drop(bench);
    start_again(&folder, move |bench| {
        bench.desk.borrow_mut().open_at_start(path);
        bench.settle();
        bench.unlock();
        assert!(!bench.has_a_line());
        switch(bench);
        assert!(bench.has_a_line());
    });
}
