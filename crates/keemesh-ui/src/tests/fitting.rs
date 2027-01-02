//! Whether everything on a page can be seen in full, whatever the size of the
//! texts, the language and the font (UI-05a).

use std::ops::ControlFlow;

use i_slint_backend_testing::{AccessibleRole, ElementHandle, ElementRoot};
use slint::{ComponentHandle, LogicalPosition, platform::WindowEvent};

use super::{bench::Bench, catalogue::wordings, fingers::DESKTOP};
use crate::generated::{
    Compact, CompactMenu, DateOwner, DatePicker, Dialog, IconRenaming, MainWindow, Metrics,
    PathDialog, Preferences, Question, Questions, Shell,
};

slint::slint! {
    #[edition = "1.19"]

    // Tells how much room a text needs.
    export component Ruler inherits Window {
        in property <string> text;
        in property <length> size;
        in property <length> room;
        out property <length> whole: line.preferred-width;
        out property <length> line-height: line.preferred-height;
        out property <length> height-in-room: wrapped.preferred-height;

        line := Text {
            text: root.text;
            font-size: root.size;
        }
        wrapped := Text {
            width: root.room;
            text: root.text;
            font-size: root.size;
            wrap: word-wrap;
        }
    }
}

/// Runs a test with the usual texts and with the largest. A thread has one
/// window, so each of them gets its own.
pub(super) fn with_text_sizes(test: impl Fn(i32) + Sync) {
    let test = &test;
    std::thread::scope(|threads| {
        for text_size in [0, 6] {
            threads.spawn(move || test(text_size));
        }
    });
}

impl Bench {
    /// Makes all texts larger by so many pixels.
    pub(super) fn enlarge(&self, pixels: i32) {
        self.window
            .global::<Preferences>()
            .invoke_set_text_size(pixels);
        self.settle();
        self.redraw();
    }

    /// The smallest window with the wide layout.
    pub(super) fn narrowest_wide(&self) -> (u32, u32) {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let width = self.window.global::<Metrics>().get_wide_from().ceil() as u32;
        (width, DESKTOP.1)
    }

    /// A low window with the wide layout, as narrow as the size of the texts
    /// allows.
    pub(super) fn narrow_desk(&self, height: u32) {
        self.resize((self.narrowest_wide().0.max(760), height));
    }

    /// Moves the page until something can be seen that is further down.
    pub(super) fn scroll_to(&self, name: &str) {
        let size = self.window.window().size();
        #[allow(clippy::cast_precision_loss)]
        let half = |length: u32| length as f32 / 2.0;
        self.scroll_at(
            LogicalPosition::new(half(size.width), half(size.height)),
            name,
        );
    }

    /// The same for a row of the tree beside the list.
    pub(super) fn scroll_tree_to(&self, name: &str) {
        self.scroll_at(LogicalPosition::new(60.0, 240.0), name);
    }

    /// The same for a row of the list, in a window like [`DESKTOP`].
    pub(super) fn scroll_list_to(&self, name: &str) {
        self.scroll_at(LogicalPosition::new(700.0, 180.0), name);
    }

    /// Turns the wheel of the mouse at this position.
    fn scroll_at(&self, position: LogicalPosition, name: &str) {
        for _ in 0..20 {
            let was_there = self.has(name);
            // Once more, so that not only its upper edge can be seen.
            self.send(WindowEvent::PointerScrolled {
                position,
                delta_x: 0.0,
                delta_y: -60.0,
            });
            self.redraw();
            if was_there {
                return;
            }
        }
    }
}

/// Something that can be seen, and where it is.
#[derive(Debug, Clone, PartialEq)]
struct Piece {
    text: String,
    /// Otherwise it is a control.
    is_text: bool,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

/// What shows only a part of its content.
const WINDOWS: [&str; 3] = ["Flickable", "ListView", "ScrollArea"];

/// What people read or press.
const CONTROLS: [AccessibleRole; 11] = [
    AccessibleRole::Button,
    AccessibleRole::Checkbox,
    AccessibleRole::Combobox,
    AccessibleRole::Groupbox,
    AccessibleRole::ListItem,
    AccessibleRole::RadioButton,
    AccessibleRole::Slider,
    AccessibleRole::Spinbox,
    AccessibleRole::Switch,
    AccessibleRole::Tab,
    AccessibleRole::TextInput,
];

fn piece(element: &ElementHandle) -> Option<Piece> {
    let is_text = element
        .bases()
        .is_some_and(|mut bases| bases.any(|base| base == "Text"));
    let is_control = || {
        element
            .accessible_role()
            .is_some_and(|role| CONTROLS.contains(&role))
    };
    let (corner, size) = (element.absolute_position(), element.size());
    if !(is_text || is_control()) || size.width <= 0.0 || size.height <= 0.0 {
        return None;
    }
    // What a row shows is its value, what it is about is its name.
    let value = is_text.then(|| element.accessible_value()).flatten();
    let text = value.or_else(|| element.accessible_label());
    let text = text.unwrap_or_default().into();
    Some(Piece {
        text,
        is_text,
        left: corner.x,
        top: corner.y,
        right: corner.x + size.width,
        bottom: corner.y + size.height,
    })
}

/// Whether a dialog, a menu or the calendar lies on the page.
fn is_covered(window: &MainWindow) -> bool {
    let has_menu = || {
        let found = ElementHandle::find_by_element_type_name(window, "MenuPanel");
        found.count() > 0
    };
    window.global::<Shell>().get_dialog() != Dialog::None
        || window.global::<Questions>().get_open() != Question::None
        || window.global::<Compact>().get_menu() != CompactMenu::None
        || window.global::<DatePicker>().get_owner() != DateOwner::None
        || window.global::<PathDialog>().get_open()
        || window.global::<IconRenaming>().get_open()
        || has_menu()
}

/// Everything below an element, each piece once.
fn pieces(root: &ElementHandle) -> Vec<Piece> {
    let mut found: Vec<Piece> = Vec::new();
    root.visit_descendants(|element| {
        if let Some(piece) = piece(&element)
            && !found.contains(&piece)
        {
            found.push(piece);
        }
        ControlFlow::<()>::Continue(())
    });
    found
}

/// Leaves of every piece only what can be seen of it where the content is
/// scrolled.
fn clip(root: &ElementHandle, pieces: &mut Vec<Piece>) {
    let mut seen: Vec<Piece> = pieces.clone();
    root.visit_descendants(|element| {
        let scrolls = |base: &str| WINDOWS.contains(&base);
        let is_window = element.type_name().is_some_and(|name| scrolls(&name))
            || element
                .bases()
                .is_some_and(|mut bases| bases.any(|base| scrolls(&base)));
        if is_window {
            let top = element.absolute_position().y;
            let bottom = top + element.size().height;
            let inside = self::pieces(&element);
            for (piece, seen) in pieces.iter().zip(&mut seen) {
                if inside.contains(piece) {
                    seen.top = seen.top.max(top);
                    seen.bottom = seen.bottom.min(bottom);
                }
            }
        }
        ControlFlow::<()>::Continue(())
    });
    seen.retain(|piece| piece.top < piece.bottom);
    *pieces = seen;
}

/// Whether two of them lie on each other. What lies in the other one does so
/// on purpose.
fn overlap(one: &Piece, other: &Piece) -> bool {
    let depth = |start: f32, end: f32, from: f32, to: f32| end.min(to) - start.max(from);
    depth(one.left, one.right, other.left, other.right) > 1.0
        && depth(one.top, one.bottom, other.top, other.bottom) > 1.0
}

/// A text of the program that does not have the room it needs. A name from the
/// user can end in dots.
fn is_cut(bench: &Bench, ruler: &Ruler, piece: &Piece) -> bool {
    let metrics = bench.window.global::<Metrics>();
    let sizes = [
        metrics.get_font_small(),
        metrics.get_font_body(),
        metrics.get_font_heading(),
        metrics.get_font_title(),
        metrics.get_font_gold(),
    ];
    ruler.set_text(piece.text.as_str().into());
    let (width, height) = (piece.right - piece.left, piece.bottom - piece.top);
    ruler.set_room(width);
    // As high as one line of a size: it has this size. Otherwise it has the
    // smallest usual one at least.
    let of_line = sizes.iter().find(|&&size| {
        ruler.set_size(size);
        (ruler.get_line_height() - height).abs() < 0.6
    });
    ruler.set_size(*of_line.unwrap_or(&sizes[0]));
    height + 1.0 < ruler.get_line_height()
        || (width + 1.0 < ruler.get_whole() && height + 1.0 < ruler.get_height_in_room())
}

/// Which texts lie on each other.
fn collisions(root: &ElementHandle, mut pieces: Vec<Piece>, out: &mut Vec<String>) {
    clip(root, &mut pieces);
    let texts = pieces
        .iter()
        .filter(|piece| piece.is_text && !piece.text.is_empty());
    let texts: Vec<_> = texts.collect();
    for (index, one) in texts.iter().enumerate() {
        for other in &texts[index + 1..] {
            // A name of a tab is there twice, once in bold.
            if one.text != other.text && overlap(one, other) {
                let (first, second) = (&one.text, &other.text);
                out.push(format!(
                    "\"{first}\" lies on \"{second}\": {one:?}, {other:?}"
                ));
            }
        }
    }
}

/// What is outside of the window or its card, cut, or on something else. The
/// buttons of a dialog have to be in sight without moving it.
pub(super) fn what_does_not_fit(bench: &Bench) -> Vec<String> {
    let ruler = bench.stage.apart(|| Ruler::new().unwrap());
    let wordings = wordings();
    let mut out = Vec::new();
    // The name of a row belongs to the user, also if the program has the same word.
    let rows: Vec<_> = bench.with_role(AccessibleRole::ListItem);
    let rows: Vec<_> = rows
        .iter()
        .filter_map(ElementHandle::accessible_label)
        .collect();
    let is_of_program = |text: &str| wordings.contains(text) && !rows.iter().any(|row| row == text);
    #[allow(clippy::cast_precision_loss)]
    let width = bench.window.window().size().width as f32;
    let root = bench.window.root_element();
    let all = pieces(&root);
    for piece in &all {
        let name = &piece.text;
        if piece.left < -0.5 || piece.right > width + 0.5 {
            out.push(format!("\"{name}\" is outside of the window: {piece:?}"));
        }
        if piece.is_text && is_of_program(name) && is_cut(bench, &ruler, piece) {
            out.push(format!("\"{name}\" is cut: {piece:?}"));
        }
    }
    if !is_covered(&bench.window) {
        collisions(&root, all, &mut out);
    }
    out.extend(bench.hidden_parts());
    root.visit_descendants(|element| {
        let role = element.accessible_role();
        if role == Some(AccessibleRole::Groupbox) || role == Some(AccessibleRole::List) {
            let left = element.absolute_position().x;
            let right = left + element.size().width;
            let inside = pieces(&element);
            for piece in &inside {
                if piece.left < left - 0.5 || piece.right > right + 0.5 {
                    let name = &piece.text;
                    out.push(format!("\"{name}\" is outside of its card: {piece:?}"));
                }
            }
            collisions(&element, inside, &mut out);
        }
        ControlFlow::<()>::Continue(())
    });
    out.sort_unstable();
    out.dedup();
    out
}
