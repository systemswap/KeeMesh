//! The setup of a central file on a server and the page of the database fit on
//! every screen, in both languages (UI-01).

use super::{
    fingers::{DESKTOP, PHONE, SMALLEST},
    server_setup::Home,
};
use crate::generated::Command;

/// Every tile and every button is inside the dialog, also on the smallest screen
/// and with a wide font.
fn the_setup_fits(language: Option<&'static str>) {
    let home = Home::new();
    let bench = home.start_in(language);
    bench.create_database("Example");
    let tiles = [
        "File or folder",
        "WebDAV",
        "SMB (Windows share)",
        "Nextcloud",
        "ownCloud",
    ];
    let ends = |name: &str| {
        let element = bench.all(name).pop().unwrap_or_else(|| panic!("{name}"));
        let (position, size) = (element.absolute_position(), element.size());
        (position, position.x + size.width, position.y + size.height)
    };
    let title = |creates: bool| {
        if creates {
            "Where should the central KDBX be?"
        } else {
            "Where is the central KDBX?"
        }
    };
    for (size, columns) in [(SMALLEST, 2), (PHONE, 2), (DESKTOP, 5)] {
        // The page behind the dialog is long.
        bench.resize((size.0, 1_600));
        bench.run(Command::DatabaseSettings);
        bench.press("Choose place…");
        bench.resize((size.0, 1_200));
        let (left, right) = {
            let (position, right, _) = ends(title(true));
            (position.x, right)
        };
        let first_row = ends(tiles[0]).0.y;
        let in_first = tiles
            .iter()
            .filter(|name| (ends(name).0.y - first_row).abs() < 1.0);
        assert_eq!(in_first.count(), columns, "{size:?}");
        for name in tiles {
            let (position, end, _) = ends(name);
            assert!(position.x >= left - 1.0, "{name} at {size:?}");
            // The title ends before the button that closes the dialog.
            assert!(
                end <= right + 60.0,
                "{name} ends at {end} of {right}, {size:?}"
            );
        }
        for place in &tiles[1..] {
            bench.press(place);
            for button in ["Back", "Connect"] {
                let (position, end, _) = ends(button);
                assert!(
                    position.x >= left - 1.0 && end <= right + 60.0,
                    "{button}, {place}"
                );
            }
            bench.press("Back");
        }
        bench.press("Cancel");
        bench.press("Done");
    }
}

#[test]
fn the_setup_fits_on_a_small_screen() {
    the_setup_fits(None);
}

#[test]
fn the_setup_fits_on_a_small_screen_in_german() {
    the_setup_fits(Some("de_DE"));
}

/// The rows for a server stay within their card like all others.
fn the_page_fits(language: Option<&'static str>) {
    let home = Home::new();
    let bench = home.start_in(language);
    home.synced(&bench);
    bench.resize((SMALLEST.0, 1_400));
    let note = "KeeMesh works with this file, also when nothing else can be reached.";
    let end = |name: &str| {
        let element = bench.all(name).pop().expect("it is on the page");
        element.absolute_position().x + element.size().width
    };
    for button in ["Change sign-in…", "View certificate…"] {
        let end_of_button = end(button);
        assert!(
            end_of_button <= end(note),
            "\"{button}\" ends at {end_of_button}"
        );
    }
}

#[test]
fn the_page_of_a_database_on_a_server_fits() {
    the_page_fits(None);
}

#[test]
fn the_page_of_a_database_on_a_server_fits_in_german() {
    the_page_fits(Some("de_DE"));
}
