//! A window with the size of a phone, and fingers on it.

use std::time::Duration;

use i_slint_backend_testing::ElementHandle;
use slint::{
    ComponentHandle, LogicalPosition,
    platform::{PointerEventButton, WindowEvent},
};

use super::bench::Bench;

/// A usual phone.
pub(super) const PHONE: (u32, u32) = (360, 720);
/// A larger one. There is room for the golden button beside the name of a database
/// (UI-59).
pub(super) const LARGE_PHONE: (u32, u32) = (412, 720);
/// The smallest window that the program allows.
pub(super) const SMALLEST: (u32, u32) = (320, 480);
/// Large enough for the wide layout.
pub(super) const DESKTOP: (u32, u32) = (1100, 720);

const FINGER: PointerEventButton = PointerEventButton::Left;

/// The middle of an element in the window.
pub(super) fn middle(element: &ElementHandle) -> LogicalPosition {
    let (corner, size) = (element.absolute_position(), element.size());
    LogicalPosition::new(corner.x + size.width / 2.0, corner.y + size.height / 2.0)
}

impl Bench {
    pub(super) fn resize(&self, size: (u32, u32)) {
        self.stage.resize(self.window.window(), size, 1.0);
        self.settle();
    }

    pub(super) fn send(&self, event: WindowEvent) {
        self.window.window().dispatch_event(event);
    }

    fn put_down(&self, position: LogicalPosition) {
        self.send(WindowEvent::PointerMoved { position });
        self.send(WindowEvent::PointerPressed {
            position,
            button: FINGER,
        });
    }

    fn lift(&self, position: LogicalPosition) {
        self.send(WindowEvent::PointerReleased {
            position,
            button: FINGER,
        });
        self.send(WindowEvent::PointerExited);
        self.settle();
    }

    /// Lets the time go on in small steps, as it does for a person.
    pub(super) fn rest(&self, milliseconds: u64) {
        for _ in 0..milliseconds / 10 {
            self.stage.advance(Duration::from_millis(10));
        }
    }

    /// Touches the middle of an element for a moment.
    pub(super) fn tap(&self, element: &ElementHandle) {
        self.tap_at(middle(element));
    }

    pub(super) fn tap_at(&self, position: LogicalPosition) {
        self.put_down(position);
        self.rest(60);
        self.lift(position);
    }

    /// Lets the finger rest on an element, and lifts it then.
    pub(super) fn hold(&self, element: &ElementHandle) {
        let position = middle(element);
        self.put_down(position);
        self.rest(700);
        self.lift(position);
    }

    /// Moves the page under a finger that starts in the middle of the window.
    /// A distance below 0 shows what is further down.
    pub(super) fn swipe(&self, distance: f32) {
        let size = self.window.window().size();
        let half = |length: u32| f32::from(u16::try_from(length / 2).unwrap());
        self.swipe_from(
            LogicalPosition::new(half(size.width), half(size.height)),
            distance,
        );
    }

    pub(super) fn swipe_from(&self, start: LogicalPosition, distance: f32) {
        self.swipe_to(start, LogicalPosition::new(start.x, start.y + distance));
    }

    /// Moves something to the left or to the right.
    pub(super) fn swipe_aside(&self, start: LogicalPosition, distance: f32) {
        self.swipe_to(start, LogicalPosition::new(start.x + distance, start.y));
    }

    fn swipe_to(&self, start: LogicalPosition, end: LogicalPosition) {
        self.put_down(start);
        for step in 1..=10_u8 {
            self.rest(20);
            let part = f32::from(step) / 10.0;
            let position = LogicalPosition::new(
                start.x + (end.x - start.x) * part,
                start.y + (end.y - start.y) * part,
            );
            self.send(WindowEvent::PointerMoved { position });
        }
        // A finger that comes to rest before it is lifted gives no swing.
        self.rest(200);
        self.lift(end);
    }
}
