//! Pictures of the messages across the window for people to look at: about the file
//! of a database and about its last save (DB-09, KDBX-04, SEC-03).

use std::path::Path;

use slint::platform::Key;

use super::{
    findings::{later_item, rewrite},
    fingers::{DESKTOP, PHONE},
    pictures::{Look, Tour, check, take},
    sample,
};
use crate::generated::{Command, Page};

/// The page in both layouts.
fn picture(tour: &Tour, name: &str) {
    for (size, layout) in [(PHONE, "narrow"), (DESKTOP, "wide")] {
        tour.bench.resize(size);
        tour.picture(&format!("{name}-{layout}"));
    }
}

fn add_group(tour: &Tour, name: &str) {
    tour.bench.run(Command::NewGroup);
    tour.bench.type_text(name);
    tour.bench.key(Key::Return);
    assert_eq!(tour.bench.page(), Page::Main);
}

/// Another program changes the file, and then replaces it by another database.
fn another_program(look: &Look) {
    let tour = Tour::new(look, &[]);
    let bench = &tour.bench;
    let path = tour.open_family();
    bench.unlock();
    sample::add_outside(&path, tour.name("Library card", "Büchereiausweis"));
    add_group(&tour, tour.name("Insurance", "Versicherung"));
    picture(&tour, "n0-merged");
    bench.press("Close message");
    sample::create_other(&path);
    add_group(&tour, tour.name("Savings", "Sparen"));
    bench.run(Command::CloseTab);
    assert_eq!(bench.page(), Page::Start);
    picture(&tour, "n1-start-saved-beside");
}

/// The database cannot be written, and nobody is there.
fn nobody_there(look: &Look) {
    let tour = Tour::new(look, &[]);
    let bench = &tour.bench;
    let path = tour.open_family();
    bench.unlock();
    protect(&path, true);
    add_group(&tour, tour.name("Insurance", "Versicherung"));
    picture(&tour, "n2-write-protected");
    bench.wait(10 * 60);
    assert_eq!(bench.page(), Page::Unlock);
    bench.run(Command::CloseTab);
    assert_eq!(bench.page(), Page::Start);
    picture(&tour, "n3-start-rescued");
    protect(&path, false);
}

fn protect(path: &Path, is_protected: bool) {
    use std::os::unix::fs::PermissionsExt;
    let mode = if is_protected { 0o400 } else { 0o600 };
    std::fs::set_permissions(path, PermissionsExt::from_mode(mode)).unwrap();
}

/// There is something in the file that is not on the screen.
fn hidden_content(look: &Look) {
    let tour = Tour::new(look, &[]);
    let bench = &tour.bench;
    let path = tour.open_family();
    let damage = |text: String| text.replacen("<IconID>", "<IconID>x", 1);
    let changes: [(&str, &dyn Fn()); 3] = [
        ("n4-unknown-content", &|| {
            rewrite(&path, later_item, |text| text);
        }),
        ("n5-damaged-content", &|| {
            rewrite(&path, |_| (), damage);
        }),
        ("n6-unplaced-content", &|| {
            let mut data = std::fs::read(&path).unwrap();
            data.extend(b"more");
            std::fs::write(&path, data).unwrap();
        }),
    ];
    for (name, change) in changes {
        change();
        bench.unlock();
        assert_eq!(bench.page(), Page::Main);
        picture(&tour, name);
        bench.press("Close message");
        bench.run(Command::Lock);
    }
}

#[test]
#[ignore = "makes pictures for people to look at"]
fn pictures_of_the_messages() {
    take(&[another_program, nobody_there, hidden_content]);
}

#[test]
fn every_message_fits() {
    check(&[another_program, nobody_there, hidden_content], &[0, 6]);
}
