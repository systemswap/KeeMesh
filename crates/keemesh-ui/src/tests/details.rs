//! The details of an entry: how much room the names of its fields have (UI-50)
//! and the address of a website (UI-53).

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use i_slint_backend_testing::ElementHandle;
use keemesh_core::{model::Time, secret::SharedText};
use keemesh_platform::{WebAddress, testing::TestFolder};
use slint::{
    LogicalPosition,
    platform::{PointerEventButton, WindowEvent},
};

use super::{
    bench::{Bench, Setup},
    fingers::PHONE,
    fitting::with_text_sizes,
    sample,
};

const LONG_NAME: &str = "Number of the customer at the branch in the old town since the move";

/// An entry with an address and with an own field of this name.
fn shown(name: &str, text_size: i32) -> Bench {
    let folder = Arc::new(TestFolder::new());
    let path = folder.path().join("Example.kdbx");
    sample::create(&path, "Example", |database, now: Time| {
        let usual = sample::usual("Bank", "somebody", "https://site.example", 0);
        let root = database.root.uuid;
        sample::entry(database, root, &usual, now, |version| {
            version.set_field(name, SharedText::from("12"), false);
            Ok(())
        })?;
        Ok(())
    });
    let setup = Setup {
        open_address: Some(count),
        ..Setup::default()
    };
    let bench = Bench::with(folder, setup);
    bench.desk.borrow_mut().open_at_start(path);
    bench.settle();
    bench.unlock();
    bench.enlarge(text_size);
    bench.select("Bank");
    bench
}

static OPENED: AtomicUsize = AtomicUsize::new(0);

fn count(address: &WebAddress) -> std::io::Result<()> {
    assert_eq!(address.as_str(), "https://site.example");
    OPENED.fetch_add(1, Ordering::SeqCst);
    Ok(())
}

/// The width of the column of the names, and the heights of the rows with the
/// user name and with the own field.
fn sizes(bench: &Bench) -> (f32, f32, f32) {
    let find = |name| ElementHandle::find_by_element_type_name(&bench.window, name);
    let rows: Vec<_> = find("FieldRow").collect();
    let cells: Vec<_> = find("ValueCell").collect();
    let starts = rows.iter().zip(&cells);
    let mut starts =
        starts.map(|(row, cell)| cell.absolute_position().x - row.absolute_position().x);
    let start = starts.next().unwrap();
    // It is the same in every row.
    assert!(starts.all(|other| (other - start).abs() < 0.1));
    let height = |row: Option<&ElementHandle>| row.unwrap().size().height;
    (start, height(rows.first()), height(rows.last()))
}

#[test]
fn long_names_of_fields_can_be_read_completely() {
    with_text_sizes(|text_size| {
        let inside = |name: &'static str| {
            let show = move || sizes(&shown(name, text_size));
            std::thread::spawn(show).join().unwrap()
        };
        let (usual, one_line, height) = inside("PIN");
        assert_eq!(height, one_line);
        // The column grows with the name.
        let (wider, _, height) = inside("Number of the customer card");
        assert!(wider > usual, "{wider} {usual}");
        assert_eq!(height, one_line);
        // Much more is left for the content, and the name breaks.
        let (widest, first, height) = inside(LONG_NAME);
        assert!(widest > wider, "{widest} {wider}");
        assert_eq!(first, one_line);
        assert!(height > one_line, "{height} {one_line}");
    });
}

/// Nothing of a name or a value in several lines is cut off, whatever stands in
/// the other rows.
#[test]
fn a_row_on_a_phone_has_room_for_all_lines_of_its_name() {
    with_text_sizes(|text_size| {
        let bench = shown(LONG_NAME, text_size);
        bench.resize(PHONE);
        let find = |name| ElementHandle::find_by_element_type_name(&bench.window, name);
        let rows: Vec<_> = find("FieldRow").collect();
        let names: Vec<_> = find("Caption").collect();
        let values: Vec<_> = find("FieldValue").collect();
        let (row, value) = (rows.last().unwrap(), values.last().unwrap());
        let inside = |element: &ElementHandle| {
            let top = element.absolute_position().y - row.absolute_position().y;
            (top, top + element.size().height)
        };
        let name = names.iter().find(|name| inside(name).0 > 0.0).unwrap();
        // The same free space above the name and below the value as in every row.
        let (top, bottom) = (inside(name).0, row.size().height - inside(value).1);
        assert!(name.size().height > 1.5 * names[0].size().height);
        assert!((8.0..12.0).contains(&top), "{text_size}: {top}");
        assert!((8.0..12.0).contains(&bottom), "{text_size}: {bottom}");
    });
}

#[test]
fn a_click_on_the_address_opens_it() {
    let bench = shown("PIN", 0);
    let find = |name| ElementHandle::find_by_element_type_name(&bench.window, name);
    let mut values = find("FieldValue");
    let address = values
        .find(|value| value.accessible_value().as_deref() == Some("https://site.example"))
        .unwrap();
    let (corner, size) = (address.absolute_position(), address.size());
    let click = |x: f32| {
        let position = LogicalPosition::new(x, corner.y + size.height / 2.0);
        let button = PointerEventButton::Left;
        bench.send(WindowEvent::PointerMoved { position });
        bench.send(WindowEvent::PointerPressed { position, button });
        bench.send(WindowEvent::PointerReleased { position, button });
        bench.settle();
        OPENED.load(Ordering::SeqCst)
    };
    // Beside it is free space.
    assert_eq!(click(corner.x + size.width - 2.0), 0);
    assert_eq!(click(corner.x + 20.0), 1);
}

#[test]
#[ignore = "makes pictures for people to look at"]
fn pictures_of_long_names() {
    let out = std::env::var_os("KEEMESH_PICTURES").expect("a folder");
    let out = std::path::Path::new(&out);
    let bench = shown(LONG_NAME, 0);
    bench.stage.save_picture(&out.join("details-long-name.png"));
    bench.resize(PHONE);
    bench.stage.save_picture(&out.join("details-phone.png"));
}
