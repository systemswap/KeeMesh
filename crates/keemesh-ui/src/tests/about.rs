//! What the program says about itself: where it comes from and with what it is
//! made (UI-58, LIC-03).

use std::{
    cell::Cell,
    sync::{Arc, Mutex},
};

use i_slint_backend_testing::ElementHandle;
use keemesh_platform::{WebAddress, testing::TestFolder};

use super::{
    bench::{Bench, Setup},
    fingers::{DESKTOP, PHONE},
};
use crate::generated::{Command, Page};

/// The addresses that were opened. Jobs run in a thread of their own.
static OPENED: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn note_down(address: &WebAddress) -> std::io::Result<()> {
    OPENED.lock().unwrap().push(address.as_str().to_owned());
    Ok(())
}

fn size_of(bench: &Bench, name: &str) -> (f32, f32) {
    let found = ElementHandle::find_by_element_type_name(&bench.window, name);
    let element = found.last().unwrap();
    (element.size().width, element.size().height)
}

#[test]
fn the_original_page_is_one_click_away() {
    let setup = Setup {
        open_address: Some(note_down),
        ..Setup::default()
    };
    let bench = Bench::with(Arc::new(TestFolder::new()), setup);
    let count = Cell::new(0);
    let opens = || {
        bench.press_on_top("Open the original page of KeeMesh");
        count.set(count.get() + 1);
        let opened = OPENED.lock().unwrap();
        assert_eq!(opened.len(), count.get());
        assert_eq!(opened.last().unwrap(), env!("CARGO_PKG_REPOSITORY"));
    };
    for size in [DESKTOP, PHONE] {
        bench.resize(size);
        bench.run(Command::Preferences);
        bench.open_section("About KeeMesh");
        opens();
        bench.press("More…");
        opens();
        // The note that the licence of Slint asks for is there, and smaller.
        let (note, link) = (
            size_of(&bench, "AboutSlint"),
            size_of(&bench, "ProjectLink"),
        );
        assert!(note.0 > 100.0 && note.1 > 80.0, "{note:?}");
        assert!(note.0 < link.0 / 2.0, "{note:?} {link:?}");
        bench.press_on_top("Close");
        while bench.page() == Page::Preferences {
            if size == PHONE {
                bench.go_back();
            } else {
                bench.press("Done");
            }
        }
    }
}
