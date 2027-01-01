//! The slider for the size of all texts and icons (UI-05a).

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use slint::{
    ComponentHandle, LogicalPosition,
    platform::{Key, PointerEventButton, WindowEvent},
};

use super::{
    bench::{Bench, start_again},
    fingers::{DESKTOP, PHONE, middle},
};
use crate::generated::{Command, Metrics, Preferences};

const NAME: &str = "Size of text and icons";
/// The way of the knob from one value to the next.
const STEP: f32 = 20.0;

fn with_settings(size: (u32, u32)) -> Bench {
    let bench = Bench::new();
    bench.resize(size);
    bench.run(Command::Preferences);
    bench.open_section("Appearance");
    bench
}

impl Bench {
    fn slider(&self) -> ElementHandle {
        let mut found = self.all(NAME);
        found.retain(|element| element.accessible_role() == Some(AccessibleRole::Slider));
        assert_eq!(found.len(), 1);
        found.remove(0)
    }

    /// The value of the slider, which all texts have at the same time.
    fn text_size(&self) -> i32 {
        let value = self.window.global::<Preferences>().get_text_size();
        let extra = self.window.global::<Metrics>().get_extra();
        assert_eq!(self.slider().accessible_value().unwrap(), value.to_string());
        #[allow(clippy::cast_possible_truncation)]
        let extra = extra as i32;
        assert_eq!(extra, value);
        value
    }

    fn saved_text_size(&self) -> Option<i64> {
        let path = self.folder.path().join("config/config.json");
        let text = std::fs::read_to_string(path).ok()?;
        let after = text.split("\"text_size_offset\":").nth(1)?;
        let number = after.split([',', '}', '\n']).next()?;
        number.trim().parse().ok()
    }

    /// Where the knob is at zero.
    fn knob_at_zero(&self) -> LogicalPosition {
        let slider = self.slider();
        LogicalPosition::new(
            slider.absolute_position().x + 10.0 + 2.0 * STEP,
            middle(&slider).y,
        )
    }

    fn take_hold(&self, position: LogicalPosition) {
        self.send(WindowEvent::PointerMoved { position });
        self.send(WindowEvent::PointerPressed {
            position,
            button: PointerEventButton::Left,
        });
        // A page that can be moved waits a moment before it passes this on.
        self.rest(150);
    }

    fn pull_to(&self, position: LogicalPosition) {
        self.send(WindowEvent::PointerMoved { position });
        self.settle();
        self.redraw();
    }
}

#[test]
fn everything_grows_while_the_knob_is_dragged() {
    for size in [DESKTOP, PHONE] {
        std::thread::scope(|threads| {
            threads.spawn(|| drags_the_knob(size));
        });
    }
}

fn drags_the_knob(size: (u32, u32)) {
    let bench = with_settings(size);
    let start = bench.knob_at_zero();
    let at = |steps: f32| LogicalPosition::new(start.x + steps * STEP, start.y);
    bench.take_hold(start);
    assert_eq!(bench.text_size(), 0);
    // The page grows and moves below the mouse. The value only follows the mouse.
    for (steps, value) in [
        (1.0, 1),
        (4.0, 4),
        (4.1, 4),
        (4.0, 4),
        (6.0, 6),
        (9.0, 6),
        (3.0, 3),
    ] {
        bench.pull_to(at(steps));
        assert_eq!(bench.text_size(), value, "{size:?}, {steps}");
    }
    assert_eq!(
        bench.saved_text_size().unwrap_or(0),
        0,
        "not before it is let go"
    );
    bench.send(WindowEvent::PointerReleased {
        position: at(3.0),
        button: PointerEventButton::Left,
    });
    bench.settle();
    assert_eq!(bench.saved_text_size(), Some(3));
    bench.pull_to(at(0.0));
    assert_eq!(bench.text_size(), 3, "it has been let go");
    start_again(&bench.folder, |bench| {
        assert!((bench.window.global::<Metrics>().get_extra() - 3.0).abs() < 0.01);
    });
}

#[test]
fn a_click_and_the_keyboard_choose_a_size() {
    let bench = with_settings(DESKTOP);
    let zero = bench.knob_at_zero();
    let place = LogicalPosition::new(zero.x + 2.0 * STEP, zero.y);
    bench.take_hold(place);
    bench.send(WindowEvent::PointerReleased {
        position: place,
        button: PointerEventButton::Left,
    });
    bench.settle();
    assert_eq!((bench.text_size(), bench.saved_text_size()), (2, Some(2)));
    assert!(bench.has("+2 px"));

    for (key, value) in [
        (Key::RightArrow, 3),
        (Key::LeftArrow, 2),
        (Key::End, 6),
        (Key::RightArrow, 6),
        (Key::Home, -2),
        (Key::LeftArrow, -2),
        (Key::UpArrow, -1),
    ] {
        bench.key(key);
        assert_eq!(bench.text_size(), value);
        assert_eq!(bench.saved_text_size(), Some(value.into()));
    }
    assert!(bench.has("−1 px"));

    bench.press("Reset");
    assert_eq!((bench.text_size(), bench.saved_text_size()), (0, Some(0)));
    assert!(bench.has("Normal") && !bench.has("Reset"));
    // The keyboard is at the slider again.
    bench.key(Key::RightArrow);
    assert_eq!(bench.text_size(), 1);
}

#[test]
fn a_finger_that_moves_the_page_changes_nothing() {
    let bench = with_settings((PHONE.0, 320));
    bench.scroll_to(NAME);
    // The name comes into view before the slider below it does.
    for _ in 0..20 {
        if bench.knob_at_zero().y < 280.0 {
            break;
        }
        bench.send(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(180.0, 160.0),
            delta_x: 0.0,
            delta_y: -40.0,
        });
        bench.settle();
    }
    let before = bench.slider().absolute_position().y;
    // The page stands at its end, so it can only move down.
    bench.swipe_from(bench.knob_at_zero(), 80.0);
    bench.settle();
    assert_eq!(bench.text_size(), 0);
    assert!(
        bench.slider().absolute_position().y > before,
        "the page moved"
    );
}
