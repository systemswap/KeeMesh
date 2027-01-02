//! The golden button for supporting KeeMesh and its dialog (UI-59). When the dialog
//! comes by itself is tested in `invitation.rs`.

use std::{
    io,
    sync::{Arc, Mutex},
};

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use keemesh_platform::{WebAddress, testing::TestFolder};
use slint::{
    Color, ComponentHandle, LogicalPosition, Model,
    platform::{Key, PointerEventButton, WindowEvent},
};

use super::{
    bench::{Bench, Setup, for_each},
    fingers::{DESKTOP, LARGE_PHONE, PHONE, SMALLEST, middle},
    fitting::with_text_sizes,
};
use crate::generated::{
    Command, Compact, CompactMenu, Dialog, Metrics, Page, Preferences, Question, Schemes, Shell,
    Support, ThemeChoice,
};

const NAME: &str = "Support KeeMesh";
const PAGE: &str = "https://ko-fi.com/systemswap";

/// How much of each channel two colours may differ, because they are rounded
/// and because the edge of the button can lie between two rows of pixels.
const NEAR: u8 = 6;

fn is_near(color: Color, red: u8, green: u8, blue: u8) -> bool {
    color.red().abs_diff(red) <= NEAR
        && color.green().abs_diff(green) <= NEAR
        && color.blue().abs_diff(blue) <= NEAR
}

/// The golden surface. The button around it can be larger, for a finger.
fn surface(bench: &Bench) -> ElementHandle {
    let mut found = ElementHandle::find_by_element_id(&bench.window, "SupportButton::surface");
    let surface = found.next().expect("the golden button");
    assert!(found.next().is_none());
    surface
}

/// So many rows at each end belong to the edge, which is round beside the heart of the
/// pill.
const EDGE: u8 = 2;

/// The colours from top to bottom between the two edges, closely beside the heart.
fn gold(bench: &Bench) -> Vec<Color> {
    let surface = surface(bench);
    let (corner, size) = (surface.absolute_position(), surface.size());
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let rows = EDGE..size.height as u8 - EDGE;
    let places: Vec<_> = rows
        .map(|row| (corner.x + 7.5, corner.y + f32::from(row) + 0.5))
        .collect();
    bench.stage.colors_at(&places)
}

fn edge(bench: &Bench) -> Color {
    let surface = surface(bench);
    let (x, top) = (middle(&surface).x, surface.absolute_position().y);
    bench.stage.colors_at(&[(x, top + 0.5)])[0]
}

fn heart(bench: &Bench) -> Color {
    let mut found = ElementHandle::find_by_element_type_name(&bench.window, "Heart");
    let middle = middle(&found.next().expect("a heart"));
    bench.stage.colors_at(&[(middle.x, middle.y)])[0]
}

/// A place between the upper and the lower edge, and its colour.
type Stop = (f32, [u8; 3]);

/// Whether the colours go from stop to stop. The row in which the step in the middle
/// lies is left out.
#[track_caller]
fn assert_gradient(colors: &[Color], stops: &[Stop], what: &str) {
    let height = f32::from(u8::try_from(colors.len()).unwrap() + 2 * EDGE);
    let mut compared = 0;
    for (row, color) in (EDGE..).zip(colors) {
        let (from, to) = (f32::from(row) / height, f32::from(row + 1) / height);
        let place = (from + to) / 2.0;
        let pair = stops
            .windows(2)
            .find(|pair| pair[0].0 <= from && to <= pair[1].0);
        let Some([(start, first), (end, last)]) = pair else {
            continue;
        };
        let part = (place - start) / (end - start);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let [red, green, blue] = [0, 1, 2].map(|channel| {
            let (first, last) = (f32::from(first[channel]), f32::from(last[channel]));
            (first + (last - first) * part).round() as u8
        });
        assert!(
            is_near(*color, red, green, blue),
            "{what}, row {row} of {height}: {color:?} and not {red}, {green}, {blue}"
        );
        compared += 1;
    }
    assert!(compared >= 12, "{what}: {compared} rows");
}

const AT_REST: [Stop; 4] = [
    (0.0, [0xFF, 0xF3, 0xBE]),
    (0.48, [0xFF, 0xD2, 0x56]),
    (0.52, [0xF7, 0xB3, 0x00]),
    (1.0, [0xFF, 0xDE, 0x7C]),
];
const BELOW_THE_MOUSE: [Stop; 4] = [
    (0.0, [0xFF, 0xFA, 0xD8]),
    (0.48, [0xFF, 0xE0, 0x83]),
    (0.52, [0xFF, 0xC0, 0x2A]),
    (1.0, [0xFF, 0xEB, 0xA8]),
];
const PRESSED: [Stop; 2] = [(0.0, [0xE5, 0xA4, 0x00]), (1.0, [0xFF, 0xD2, 0x56])];

#[test]
fn the_button_is_the_same_gold_with_every_colour_scheme() {
    let bench = Bench::new();
    let schemes = bench.window.global::<Schemes>().get_all().row_count();
    let last = i32::try_from(schemes).unwrap() - 1;
    for size in [DESKTOP, PHONE] {
        bench.resize(size);
        let (rest, red) = (gold(&bench), heart(&bench));
        assert_gradient(&rest, &AT_REST, "at rest");
        let brown = edge(&bench);
        assert!(is_near(brown, 0xC8, 0x94, 0x0B), "{brown:?}");
        assert!(is_near(red, 0xD6, 0x2B, 0x3A), "{red:?}");
        for scheme in [0, last / 2, last] {
            for choice in [ThemeChoice::Light, ThemeChoice::Dark] {
                let preferences = bench.window.global::<Preferences>();
                preferences.invoke_set_colour_scheme(scheme);
                preferences.invoke_set_theme(choice);
                bench.settle();
                assert_eq!(gold(&bench), rest, "{size:?}, {scheme}, {choice:?}");
                assert_eq!(heart(&bench), red, "{size:?}, {scheme}, {choice:?}");
                assert_eq!(edge(&bench), brown, "{size:?}, {scheme}, {choice:?}");
            }
        }

        let position = middle(&surface(&bench));
        bench.send(WindowEvent::PointerMoved { position });
        bench.redraw();
        assert_gradient(&gold(&bench), &BELOW_THE_MOUSE, "below the mouse");
        let button = PointerEventButton::Left;
        bench.send(WindowEvent::PointerPressed { position, button });
        bench.rest(100);
        assert_gradient(&gold(&bench), &PRESSED, "pressed");
        // Whoever lets go beside it has changed their mind.
        bench.send(WindowEvent::PointerMoved {
            position: LogicalPosition::new(position.x, position.y + 200.0),
        });
        bench.send(WindowEvent::PointerReleased {
            position: LogicalPosition::new(position.x, position.y + 200.0),
            button,
        });
        bench.send(WindowEvent::PointerExited);
        bench.settle();
        assert_eq!(bench.dialog(), Dialog::None);
        assert_eq!(gold(&bench), rest);
    }
}

/// Its left and right, and its upper and lower edge.
fn edges(element: &ElementHandle) -> (f32, f32, f32, f32) {
    let (corner, size) = (element.absolute_position(), element.size());
    (
        corner.x,
        corner.x + size.width,
        corner.y,
        corner.y + size.height,
    )
}

fn button(bench: &Bench, name: &str) -> ElementHandle {
    let mut found = bench.all(name);
    found.retain(|element| element.accessible_role() == Some(AccessibleRole::Button));
    assert_eq!(found.len(), 1, "{name}");
    found.remove(0)
}

#[test]
fn it_is_beside_the_settings_and_lower_than_they_are() {
    with_text_sizes(|text_size| {
        let bench = Bench::new();
        bench.enlarge(text_size);
        bench.create_database("Example");
        for size in [DESKTOP, bench.narrowest_wide()] {
            bench.resize(size);
            let (settings, golden) = (button(&bench, "Settings"), surface(&bench));
            let (left, _, top, bottom) = edges(&settings);
            let (_, right, own_top, own_bottom) = edges(&golden);
            let gap = left - right;
            assert!(
                (0.0..=12.0).contains(&gap),
                "{text_size:+}, {size:?}: {gap}"
            );
            assert!(own_top > top && own_bottom < bottom, "{text_size:+}");
            let height = golden.size().height;
            let metrics = bench.window.global::<Metrics>();
            let room_for_text = metrics.get_font_gold() * 1.5;
            assert!(height >= 24.0 && height >= room_for_text, "{height}");
            assert!(text_size > 0 || height == 24.0, "{height}");
            // The word is there, in black, and the colours are not the only sign.
            let words = ElementHandle::find_by_element_type_name(&bench.window, "Label");
            let word = words.filter(|word| word.size().height > 0.0).find(|word| {
                let (from, to, above, below) = edges(word);
                let (start, ..) = edges(&golden);
                from >= start && to <= right && above >= own_top && below <= own_bottom
            });
            let (from, to, above, below) = edges(&word.expect("a word"));
            assert!(to - from > 30.0, "{}", to - from);
            let mut places = Vec::new();
            let mut y = above + 0.5;
            while y < below {
                let mut x = from + 0.5;
                while x < to {
                    places.push((x, y));
                    x += 1.0;
                }
                y += 1.0;
            }
            let colors = bench.stage.colors_at(&places);
            let black = colors
                .iter()
                .filter(|color| color.red() < 0x40 && color.green() < 0x40 && color.blue() < 0x40);
            assert!(black.count() > 20);
        }
    });
}

/// Everywhere where the settings can be opened as well.
#[test]
fn it_is_where_the_settings_are() {
    let bench = Bench::new();
    let compact = bench.window.global::<Compact>();
    let look = |page: Page, where_it_is: [bool; 3]| {
        for (size, is_expected) in [DESKTOP, LARGE_PHONE, PHONE].into_iter().zip(where_it_is) {
            bench.resize(size);
            assert_eq!(bench.page(), page, "{size:?}");
            assert_eq!(bench.has(NAME), is_expected, "{page:?}, {size:?}");
            if !is_expected {
                continue;
            }
            // The settings are beside it or in the menu beside it.
            if size == DESKTOP {
                assert!(bench.has("Settings"), "{page:?}");
            } else {
                compact.invoke_open_menu(CompactMenu::More);
                bench.settle();
                assert!(bench.has("Settings"), "{page:?}, {size:?}");
                bench.key(Key::Escape);
                assert_eq!(compact.get_menu(), CompactMenu::None);
            }
        }
        bench.resize(DESKTOP);
    };
    look(Page::Start, [true, true, true]);
    bench.create_database("Example");
    bench.add_entry("Mail");
    // The narrow layout shows the list and not the page of the entry.
    bench.select_in_tree("Example");
    // On a usual phone the name of the database needs the room.
    look(Page::Main, [true, true, false]);
    bench.run(Command::Lock);
    look(Page::Unlock, [true, true, true]);
    bench.unlock();
    bench.resize(LARGE_PHONE);
    bench.tap_row("Mail");
    assert_eq!(bench.page(), Page::Entry);
    assert!(!bench.has(NAME));
    bench.go_back();
    bench.run(Command::Search);
    assert!(!bench.has(NAME));
}

/// In the narrow bar nothing lies on top of something else, and the name of the
/// database can still be read.
#[test]
fn the_pill_leaves_room_for_everything_beside_it() {
    with_text_sizes(|text_size| {
        let bench = Bench::new();
        bench.enlarge(text_size);
        bench.create_database("Example");
        let mut seen = Vec::new();
        for page in [Page::Main, Page::Unlock] {
            for (width, height) in [SMALLEST, PHONE, (392, 720), LARGE_PHONE, (560, 720)] {
                bench.resize((width, height));
                let what = format!("{text_size:+}, {page:?}, {width}");
                let bar = ElementHandle::find_by_element_type_name(&bench.window, "CompactBar");
                let bar = edges(&bar.last().expect("a bar"));
                let mut buttons: Vec<_> = bench
                    .with_role(AccessibleRole::Button)
                    .iter()
                    .map(edges)
                    .filter(|&(_, _, top, bottom)| top >= bar.2 && bottom <= bar.3)
                    .collect();
                buttons.sort_by(|one, other| one.0.total_cmp(&other.0));
                assert!(buttons.len() >= 2, "{what}: {buttons:?}");
                for pair in buttons.windows(2) {
                    assert!(pair[0].1 <= pair[1].0 + 0.5, "{what}: {buttons:?}");
                }
                assert!(buttons.last().unwrap().1 <= bar.1 + 0.5, "{what}");
                if !bench.has(NAME) {
                    continue;
                }
                seen.push((page, width));
                let button = button(&bench, NAME).size();
                assert!(button.width >= 48.0 && button.height >= 48.0, "{what}");
                let title = width_of_title(&bench);
                assert!(title >= 96.0, "{what}: {title}");
                let corner = surface(&bench).absolute_position();
                assert!(
                    corner.x.fract() == 0.0 && corner.y.fract() == 0.0,
                    "{what}: {corner:?} is not on a whole pixel"
                );
                let pill = surface(&bench).size();
                assert!(pill.height < 30.0 && pill.width < 45.0, "{what}: {pill:?}");
            }
            if page == Page::Main {
                bench.run(Command::Lock);
            }
        }
        assert!(seen.contains(&(Page::Unlock, SMALLEST.0)), "{seen:?}");
        assert!(seen.contains(&(Page::Main, 560)), "{seen:?}");
        if text_size == 0 {
            assert!(seen.contains(&(Page::Main, 392)), "{seen:?}");
        }
    });
}

/// The width of the name of the database in the bar.
fn width_of_title(bench: &Bench) -> f32 {
    let titles = ElementHandle::find_by_element_type_name(&bench.window, "DatabaseTitle");
    titles.last().expect("a name").size().width
}

/// The addresses that were opened. Jobs run in a thread of their own.
static OPENED: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn note_down(address: &WebAddress) -> io::Result<()> {
    OPENED.lock().unwrap().push(address.as_str().to_owned());
    Ok(())
}

fn with_browser(open: fn(&WebAddress) -> io::Result<()>) -> Bench {
    let setup = Setup {
        open_address: Some(open),
        ..Setup::default()
    };
    Bench::with(Arc::new(TestFolder::new()), setup)
}

#[test]
fn only_the_button_of_the_dialog_opens_the_page() {
    let bench = with_browser(note_down);
    let is_opened = || !std::mem::take(&mut *OPENED.lock().unwrap()).is_empty();
    for size in [DESKTOP, PHONE] {
        bench.resize(size);
        for way in ["a click", "Escape", "Close", "Maybe later", "Enter"] {
            if way == "a click" {
                bench.tap(&button(&bench, NAME));
            } else {
                bench.press(NAME);
            }
            assert_eq!(bench.dialog(), Dialog::Support, "{way}");
            assert!(bench.has("Thank you for using KeeMesh."));
            // The address is there to read.
            assert!(bench.has_text(PAGE));
            match way {
                "a click" | "Escape" => bench.key(Key::Escape),
                "Close" => bench.press_on_top("Close"),
                "Maybe later" => bench.press("Maybe later"),
                // The keyboard is on the harmless button.
                _ => bench.key(Key::Return),
            }
            assert_eq!(bench.dialog(), Dialog::None, "{way}");
            assert!(!is_opened(), "{way}");
        }
        bench.press(NAME);
        bench.press("Support");
        assert_eq!(bench.dialog(), Dialog::None);
        let opened = std::mem::take(&mut *OPENED.lock().unwrap());
        assert_eq!(opened, [PAGE]);
        // Without the dialog there is nothing to open.
        bench.window.global::<Support>().invoke_open_page();
        bench.settle();
        assert!(!is_opened());
    }
}

#[test]
fn the_keyboard_gets_to_the_button_and_to_the_page() {
    for_each([DESKTOP, PHONE], |size| {
        let bench = with_browser(|_| Err(io::ErrorKind::NotFound.into()));
        bench.resize(size);
        let mut steps = 0;
        while bench.dialog() != Dialog::Support {
            steps += 1;
            assert!(
                steps < 20,
                "the button is not among the steps of the keyboard"
            );
            bench.key(Key::Tab);
            // Only the golden button opens this dialog, so others are not pressed.
            if is_focused(&bench) {
                bench.key(Key::Space);
            }
        }
        bench.key(Key::Tab);
        bench.key(Key::Return);
        assert_eq!(bench.dialog(), Dialog::None, "{size:?}");
        assert!(bench.has_text("The address cannot be opened."), "{size:?}");
        // The same is said about the page of the program.
        bench.press("Close message");
        assert!(!bench.has_text("The address cannot be opened."));
        bench.window.global::<Shell>().invoke_open_repository();
        bench.settle();
        assert!(bench.has_text("The address cannot be opened."), "{size:?}");
    });
}

/// Whether there is a ring around the golden button.
fn is_focused(bench: &Bench) -> bool {
    let golden = edges(&surface(bench));
    let rings = ElementHandle::find_by_element_type_name(&bench.window, "FocusRing");
    let mut rings = rings.filter(|ring| edges(ring) == golden);
    let ring = rings.next().expect("the ring of the button");
    let (left, right, top, _) = edges(&ring);
    let middle = (left + right) / 2.0;
    // On the ring above the button, and above the ring.
    let colors = bench
        .stage
        .colors_at(&[(middle, top - 2.5), (middle, top - 5.5)]);
    colors[0] != colors[1]
}

/// Something else is open already. It is not replaced.
#[test]
fn the_button_waits_for_what_is_open() {
    let setup = Setup {
        is_first_start: true,
        ..Setup::default()
    };
    let bench = Bench::with(Arc::new(TestFolder::new()), setup);
    let open = || {
        bench.window.global::<Support>().invoke_open();
        bench.settle();
    };
    open();
    assert_eq!(
        (bench.question(), bench.dialog()),
        (Question::FirstNote, Dialog::None)
    );
    bench.press("Understood");
    bench.run(Command::About);
    open();
    assert_eq!(bench.dialog(), Dialog::About);
}
