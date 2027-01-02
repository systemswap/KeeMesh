//! The small texts that say what an icon stands for (UI-07, UI-50).

use i_slint_backend_testing::ElementHandle;
use slint::{ComponentHandle, Rgba8Pixel, SharedPixelBuffer, platform::WindowEvent};

use super::{
    bench::{Bench, fill},
    central::NO_CENTRAL,
};
use crate::generated::Command;

/// The points of the caret in a field, which comes and goes all the time.
const CARET: usize = 30;

/// How many points of the window differ outside an element, which itself
/// changes its colour below the mouse.
fn changed_beside(
    element: &ElementHandle,
    before: &SharedPixelBuffer<Rgba8Pixel>,
    after: &SharedPixelBuffer<Rgba8Pixel>,
) -> usize {
    let (corner, size) = (element.absolute_position(), element.size());
    let is_in = |place: usize| {
        let width = usize::try_from(before.width()).unwrap();
        #[allow(clippy::cast_precision_loss)]
        let (x, y) = ((place % width) as f32, (place / width) as f32);
        (corner.x..corner.x + size.width).contains(&x)
            && (corner.y..corner.y + size.height).contains(&y)
    };
    let pairs = before.as_slice().iter().zip(after.as_slice());
    let changed = pairs.enumerate().filter(|(_, (old, new))| old != new);
    changed.filter(|(place, _)| !is_in(*place)).count()
}

/// Whether a small text appears for a button, and goes with the mouse.
fn has_tip(bench: &Bench, name: &str) -> bool {
    let button = bench.all(name).pop().expect(name);
    bench.redraw();
    let (before, _) = bench.stage.draw();
    bench.point_at(&button);
    let (with_tip, _) = bench.stage.draw();
    let window = bench.window.window();
    window.dispatch_event(WindowEvent::PointerExited);
    bench.settle();
    bench.redraw();
    let (after, _) = bench.stage.draw();
    let left_over = changed_beside(&button, &before, &after);
    assert!(left_over <= CARET, "{name}: {left_over}");
    changed_beside(&button, &before, &with_tip) > 20 * CARET
}

#[test]
fn a_button_with_an_icon_says_what_it_is_for() {
    let bench = Bench::new();
    bench.create_database("Example");
    bench.add_entry("Mail");
    for name in ["Lock", "Menu", "Support KeeMesh", NO_CENTRAL] {
        assert!(has_tip(&bench, name), "{name}");
    }
    bench.run(Command::EditEntry);
    for name in ["Show password", "Generate password"] {
        assert!(has_tip(&bench, name), "{name}");
    }
}

#[test]
fn the_lock_and_the_eye_of_a_field_explain_themselves() {
    let bench = Bench::new();
    bench.create_database("Example");
    bench.add_entry("Mail");
    bench.run(Command::EditEntry);
    bench.select_tab("Fields and files");
    bench.press("Add field");
    let name = |text: &str| fill(text, &["New field"]);
    let hint = |text: &str| {
        let button = bench.all(&name(text)).pop().unwrap();
        String::from(button.accessible_description().unwrap())
    };
    let (protect, show, hide) = ("Protect {}", "Show {}", "Hide {}");
    assert!(has_tip(&bench, &name(protect)));
    assert!(hint(protect).starts_with("After a click"));
    bench.press(&name(protect));
    assert!(has_tip(&bench, &name(protect)));
    assert!(hint(protect).contains("is protected"));
    assert!(has_tip(&bench, &name(hide)));
    assert!(hint(hide).contains("can be read"));
    bench.press(&name(hide));
    assert!(has_tip(&bench, &name(show)));
    assert!(hint(show).contains("is hidden"));
}
