//! The colours that tell where an area begins, and the rows of a list from each
//! other (UI-10, UI-42).

use i_slint_backend_testing::ElementHandle;
use slint::{Color, ComponentHandle, LogicalPosition, platform::WindowEvent};

use super::{
    bench::{Bench, LIST, TREE, open_filled_on_shelf},
    fingers::{DESKTOP, PHONE},
    fitting::with_text_sizes,
    sample,
};
use crate::generated::{Browser, Metrics, Page, Theme};

/// Thirty entries, "Entry 00" to "Entry 29", in the topmost group. In the
/// compact layout they come after the row of this group.
fn with_entries() -> Bench {
    let (bench, _) = open_filled_on_shelf(Vec::new(), |database, now| {
        let root = database.root.uuid;
        for number in 0..30 {
            let title = format!("Entry {number:02}");
            let usual = sample::usual(&title, "someone", "", 0);
            sample::entry(database, root, &usual, now, |_| Ok(()))?;
        }
        Ok(())
    });
    bench
}

fn only(bench: &Bench, kind: &str) -> ElementHandle {
    let mut found = ElementHandle::find_by_element_type_name(&bench.window, kind);
    let element = found.next().expect(kind);
    assert!(found.next().is_none(), "one {kind}");
    element
}

/// The ground of every row that can be seen in full, beside what is drawn on it,
/// with the number of the entry.
fn grounds(bench: &Bench, list: &str, kind: &str) -> Vec<(usize, Color)> {
    let area = only(bench, kind);
    let bottom = area.absolute_position().y + area.size().height;
    // Rows go on below the titles of the columns.
    let metrics = bench.window.global::<Metrics>();
    let has_head = kind == "EntryList" && !metrics.get_compact();
    let head = if has_head {
        metrics.get_title_row()
    } else {
        0.0
    };
    let top = area.absolute_position().y + head;
    let mut rows = Vec::new();
    for title in bench.rows(list) {
        let Some(number) = title.strip_prefix("Entry ") else {
            continue;
        };
        let row = bench.row(&title, list);
        let (corner, size) = (row.absolute_position(), row.size());
        if corner.y >= top && corner.y + size.height <= bottom {
            let ends = [corner.y + 1.0, corner.y + size.height - 1.5];
            rows.push((
                number.parse::<usize>().unwrap(),
                ends.map(|y| (corner.x + 2.0, y)),
            ));
        }
    }
    let places: Vec<_> = rows.iter().flat_map(|(_, places)| *places).collect();
    let colors = bench.stage.colors_at(&places);
    let numbers = rows.iter().map(|(number, _)| *number);
    let pairs = numbers.zip(colors.chunks(2));
    let one = pairs.map(|(number, colors)| {
        // From its upper to its lower edge: no line between two rows.
        assert_eq!(colors[0], colors[1], "Entry {number}");
        (number, colors[0])
    });
    one.collect()
}

/// Every second row is coloured, and stays so when the list rolls.
#[test]
fn the_stripes_belong_to_the_rows() {
    let bench = with_entries();
    let theme = bench.window.global::<Theme>();
    let wide = (
        LIST,
        "EntryList",
        [theme.get_surface(), theme.get_surface_stripe()],
        0,
    );
    // The row of the group is the first one there.
    let compact = (
        TREE,
        "TreeList",
        [theme.get_background(), theme.get_background_stripe()],
        1,
    );
    for (size, (list, kind, colors, before)) in [(DESKTOP, wide), (PHONE, compact)] {
        bench.resize(size);
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..12 {
            bench.redraw();
            let rows = grounds(&bench, list, kind);
            assert!(rows.len() > 3, "{size:?}: {rows:?}");
            for (number, color) in rows {
                assert_eq!(color, colors[(number + before) % 2], "{size:?}, {number}");
                seen.insert(number);
            }
            let middle = only(&bench, kind);
            let (corner, size) = (middle.absolute_position(), middle.size());
            let position =
                LogicalPosition::new(corner.x + size.width / 2.0, corner.y + size.height / 2.0);
            bench.send(WindowEvent::PointerScrolled {
                position,
                delta_x: 0.0,
                delta_y: -75.0,
            });
            bench.send(WindowEvent::PointerExited);
        }
        assert!(seen.len() > 20, "{size:?}: {seen:?}");
    }
}

/// The matches of a search on a phone are a list of their own.
#[test]
fn the_matches_on_a_phone_have_stripes_too() {
    let bench = with_entries();
    bench.resize(PHONE);
    bench
        .window
        .global::<Browser>()
        .invoke_search("Entry".into());
    bench.settle();
    bench.redraw();
    let theme = bench.window.global::<Theme>();
    let colors = [theme.get_background(), theme.get_background_stripe()];
    let rows = grounds(&bench, LIST, "EntryList");
    assert!(rows.len() > 3, "{rows:?}");
    for (number, color) in rows {
        assert_eq!(color, colors[number % 2], "{number}");
    }
}

#[test]
fn the_head_of_the_list_is_coloured() {
    let bench = with_entries();
    bench.redraw();
    let list = only(&bench, "EntryList");
    let (corner, size) = (list.absolute_position(), list.size());
    let band = bench.window.global::<Theme>().get_band();
    let first = bench.row("Entry 00", LIST).absolute_position().y;
    let places = [
        (corner.x + 1.0, corner.y + 1.0),
        (corner.x + size.width - 2.0, corner.y + 1.0),
        (corner.x + 1.0, first - 1.0),
        (corner.x + size.width - 2.0, first - 1.0),
    ];
    assert_eq!(bench.stage.colors_at(&places), [band; 4]);
}

/// The bar begins 5 px beside the icon and ends 5 px beside the last button. It
/// does not reach the edges of its area.
#[test]
fn a_bar_lies_behind_the_head_of_an_entry() {
    with_text_sizes(|text_size| {
        let bench = with_entries();
        bench.enlarge(text_size);
        bench.select("Entry 03");
        bench.redraw();
        let edges = |element: &ElementHandle| {
            let (corner, size) = (element.absolute_position(), element.size());
            (
                corner.x,
                corner.x + size.width,
                corner.y,
                corner.y + size.height,
            )
        };
        let look = |tile: &str, area: &str| {
            let bar = edges(&only(&bench, "HeadBar"));
            let mut tiles = ElementHandle::find_by_element_id(&bench.window, tile);
            let tile = edges(&tiles.next().unwrap());
            let area = edges(&only(&bench, area));
            assert!((tile.0 - bar.0 - 5.0).abs() < 0.1, "{tile:?} {bar:?}");
            assert!(tile.2 >= bar.2 + 5.0 && tile.3 <= bar.3 - 5.0);
            assert!(bar.0 >= area.0 + 5.0 && bar.1 <= area.1 - 5.0);
            assert!(bar.2 >= area.2 + 5.0 && bar.3 < area.3);
            // Inside of the bar, between its edge and the icon.
            let place = (bar.0 + 2.0, (bar.2 + bar.3) / 2.0);
            let band = bench.window.global::<Theme>().get_band();
            assert_eq!(bench.stage.colors_at(&[place]), [band]);
            bar
        };
        let bar = look("DetailPane::tile", "DetailPane");
        let button = edges(&bench.all("Edit")[0]);
        assert!((bar.1 - button.1 - 5.0).abs() < 0.1, "{bar:?} {button:?}");
        assert!(button.2 >= bar.2 + 5.0 && button.3 <= bar.3 - 5.0);
        // The same head on the page of a phone, where the buttons are in the bar at the top.
        bench.resize(PHONE);
        assert_eq!(bench.page(), Page::Entry);
        bench.redraw();
        look("EntryPage::tile", "EntryPage");
    });
}
