//! How long the window takes with a large database (UI-04), and with one that
//! has many icons of its own (ICON-20).
//!
//! ```text
//! SLINT_EMIT_DEBUG_INFO=1 cargo test --release -p keemesh-ui speed -- --ignored --nocapture --test-threads 1
//! ```

// The numbers are for whoever runs this.
#![allow(clippy::print_stderr)]

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use keemesh_core::{edit, model::Value};
use keemesh_platform::testing::TestFolder;
use slint::{ComponentHandle, Model, platform::Key};

use super::{
    bench::{Bench, Setup, TREE},
    sample,
};
use crate::generated::{Command, IconList, Page, PictureState};

fn measure<T>(what: &str, act: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let result = act();
    let time = start.elapsed();
    eprintln!("{what:<44} {:>8.1} ms", time.as_secs_f64() * 1_000.0);
    result
}

#[test]
#[ignore = "measures, and needs an optimised build to mean anything"]
fn a_large_database() {
    let folder = Arc::new(TestFolder::new());
    let path = folder.path().join("Large.kdbx");
    sample::large(&path, 50, 100);
    let bench = measure("start, with the first picture", || {
        Bench::with(folder, Setup::default())
    });
    bench.desk.borrow_mut().open_at_start(path);
    bench.settle();
    bench.type_password("Master password", sample::PASSWORD);
    // Every group is open, so the tree has 5,051 rows.
    measure("unlock and show the tree", || bench.press("Unlock"));
    measure("draw the same picture again", || bench.redraw());
    measure("close a group in the tree", || bench.toggle("Group 000"));
    measure("open it again", || bench.toggle("Group 000"));
    measure("close the topmost group", || bench.toggle("Large"));
    measure("open it again", || bench.toggle("Large"));
    measure("select a group with 100 entries", || {
        bench.click_at(&bench.row("Group 000", TREE), 1);
    });
    measure("thirty steps through the tree", || {
        for _ in 0..30 {
            bench.key(Key::DownArrow);
        }
    });
    assert_eq!(bench.marked(TREE).as_deref(), Some("Entry 000-0029"));
    measure("open the editor", || bench.run(Command::EditEntry));
    measure("ten letters in the editor", || {
        bench.type_text("abcdefghij")
    });
    measure("save the entry", || bench.press("Save"));
    measure("jump to the last entry", || bench.key(Key::End));
    // One letter after the other, each with its own list of results.
    bench.run(Command::Search);
    measure("first letter of a search with 5,000 results", || {
        bench.type_text("e");
    });
    measure("next letter", || bench.type_text("n"));
    measure("ten steps through the results", || {
        for _ in 0..10 {
            bench.key(Key::DownArrow);
        }
    });
    measure("search with ten results", || bench.type_text("try 007-001"));
    // Whatever the computer: nobody waits for so long.
    let slowest = Duration::from_secs(5);
    let start = Instant::now();
    bench.add_entry("One");
    assert!(start.elapsed() < slowest);
    eprintln!("add an entry and save: {:?}", start.elapsed());
}

/// A picture of the size that websites offer. Each number gives another one.
fn picture(number: u32) -> Vec<u8> {
    const SIDE: u32 = 128;
    let places = (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| (x, y)));
    let pixels = places.flat_map(|(x, y)| {
        let shade =
            |factor: u32| u8::try_from((x * factor + y * number + number / 7) % 256).unwrap();
        [shade(1), shade(3), shade(5), 255]
    });
    let pixels: Vec<u8> = pixels.collect();
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, SIDE, SIDE);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&pixels).unwrap();
    writer.finish().unwrap();
    file
}

/// 1,000 icons, each with an entry that uses it.
#[test]
#[ignore = "measures, and needs an optimised build to mean anything"]
fn many_icons() {
    const ICONS: u32 = 1_000;
    let folder = Arc::new(TestFolder::new());
    let path = folder.path().join("Pictures.kdbx");
    sample::create(&path, "Pictures", |database, now| {
        let root = database.root.uuid;
        for number in 0..ICONS {
            let name = format!("Icon {number:04}");
            let icon = edit::add_icon(database, picture(number).into(), &name, now)?;
            let title = format!("Entry {number:04}");
            let usual = sample::usual(&title, "somebody", "", 1);
            sample::entry(database, root, &usual, now, |version| {
                version.custom_icon = Value::Known(icon);
                Ok(())
            })?;
        }
        Ok(())
    });
    let size = std::fs::metadata(&path).unwrap().len();
    eprintln!("the file has {} kB", size / 1_000);

    let bench = Bench::with(folder, Setup::default());
    bench.desk.borrow_mut().open_at_start(path);
    bench.settle();
    bench.type_password("Master password", sample::PASSWORD);
    measure("unlock, decode all pictures of the tree", || {
        bench.press("Unlock");
    });
    measure("draw the same picture again", || bench.redraw());
    measure("jump to the last entry", || bench.key(Key::End));
    measure("open the editor", || bench.run(Command::EditEntry));
    measure("show the icons to choose from", || bench.select_tab("Icon"));
    measure("draw the same picture again", || bench.redraw());
    measure("first letter of a search", || {
        bench.enter("Search icons", "i");
    });
    measure("search with ten results", || {
        bench.enter("Search icons", "Icon 077");
    });
    measure("search with all again", || bench.enter("Search icons", ""));
    bench.press("Cancel");
    assert_eq!(bench.page(), Page::Main);

    bench.run(Command::Preferences);
    measure("show all icons in the settings", || {
        bench.open_section("Icons");
    });
    let icons = bench.window.global::<IconList>();
    assert!(
        icons
            .get_rows()
            .iter()
            .all(|row| row.icon.state == PictureState::Ready)
    );
    measure("draw the same picture again", || bench.redraw());
    bench.select("Icon 0000");
    measure("thirty steps through the list", || {
        for _ in 0..30 {
            bench.key(Key::DownArrow);
        }
    });
    measure("select all", || bench.control_key('a'));
    measure("ask before all are removed", || bench.key(Key::Delete));
    measure("remove all and save", || bench.press("Remove"));
    assert_eq!(icons.get_rows().row_count(), 0);
}
