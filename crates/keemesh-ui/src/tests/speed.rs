//! How long the window takes with a large database (UI-04).
//!
//! ```text
//! SLINT_EMIT_DEBUG_INFO=1 cargo test --release -p keemesh-ui large_database -- --ignored --nocapture
//! ```

// The numbers are for whoever runs this.
#![allow(clippy::print_stderr)]

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use keemesh_platform::testing::TestFolder;
use slint::platform::Key;

use super::{
    bench::{Bench, Setup, TREE},
    sample,
};
use crate::generated::Command;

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
