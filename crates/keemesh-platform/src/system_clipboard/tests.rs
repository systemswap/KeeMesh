//! The clipboard of X11 as other programs see it.
//!
//! The tests run themselves again under `xvfb-run`, which starts an X server
//! of their own. No other program is there, and nothing appears on the
//! screen. Without the tool the tests say so and pass, see
//! [`crate::testing::skip`].

use std::{
    env,
    process::Command,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use x11rb::{
    COPY_DEPTH_FROM_PARENT, CURRENT_TIME,
    connection::Connection,
    protocol::{
        Event,
        xproto::{
            Atom, AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, PropMode,
            SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, SelectionRequestEvent, Window,
            WindowClass,
        },
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

use super::SystemClipboard;
use crate::{Clipboard, testing::skip};

/// Is set in the process that has an X server.
const INSIDE: &str = "KEEMESH_TEST_X11";

/// How long another program may take for an answer.
const PATIENCE: Duration = Duration::from_secs(5);

/// Runs `test` in this process if it has an X server of its own. Otherwise
/// starts a process that has one, for the test with this name.
fn with_x11(name: &str, test: fn()) {
    if env::var_os(INSIDE).is_some() {
        return test();
    }
    let is_there = Command::new("xvfb-run").arg("--help").output().is_ok();
    if !is_there {
        return skip("xvfb-run", "not installed");
    }
    let output = Command::new("xvfb-run")
        .arg("--auto-servernum")
        .arg(env::current_exe().unwrap())
        .args(["--exact", &format!("system_clipboard::tests::{name}")])
        .env(INSIDE, "1")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && text.contains("1 passed"),
        "{text}"
    );
}

/// Another program at the same X server.
struct Program {
    connection: RustConnection,
    window: Window,
}

impl Program {
    fn start() -> Self {
        let (connection, screen) = RustConnection::connect(None).unwrap();
        let window = connection.generate_id().unwrap();
        let screen = &connection.setup().roots[screen];
        connection
            .create_window(
                COPY_DEPTH_FROM_PARENT,
                window,
                screen.root,
                0,
                0,
                1,
                1,
                0,
                WindowClass::INPUT_OUTPUT,
                0,
                &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
            )
            .unwrap();
        connection.flush().unwrap();
        Self { connection, window }
    }

    fn atom(&self, name: &str) -> Atom {
        let cookie = self.connection.intern_atom(false, name.as_bytes());
        cookie.unwrap().reply().unwrap().atom
    }

    fn event(&self, patience: Duration) -> Option<Event> {
        let end = Instant::now() + patience;
        while Instant::now() < end {
            if let Some(event) = self.connection.poll_for_event().unwrap() {
                return Some(event);
            }
            thread::sleep(Duration::from_millis(5));
        }
        None
    }

    /// What the clipboard holds in this form, or `None` if it does not have
    /// it.
    fn paste(&self, form: &str) -> Option<Vec<u8>> {
        let (clipboard, form, place) = (self.atom("CLIPBOARD"), self.atom(form), self.atom("P"));
        self.connection
            .convert_selection(self.window, clipboard, form, place, CURRENT_TIME)
            .unwrap();
        self.connection.flush().unwrap();
        let answer = loop {
            match self.event(PATIENCE).expect("an answer") {
                Event::SelectionNotify(answer) => break answer,
                _ => continue,
            }
        };
        if answer.property == u32::from(AtomEnum::NONE) {
            return None;
        }
        let property =
            self.connection
                .get_property(true, self.window, place, AtomEnum::ANY, 0, u32::MAX / 4);
        Some(property.unwrap().reply().unwrap().value)
    }

    fn text(&self) -> Option<String> {
        self.paste("UTF8_STRING")
            .map(|text| String::from_utf8(text).unwrap())
    }

    /// Waits until this program sees `text`, or nothing if it is empty. The
    /// server may answer a program before it hears of a change by another one
    /// that came first.
    fn sees(&self, text: &str) {
        let end = Instant::now() + PATIENCE;
        loop {
            let seen = self.text().unwrap_or_default();
            if seen == text {
                return;
            }
            assert!(Instant::now() < end, "{seen:?} instead of {text:?}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Becomes the owner of a selection.
    fn own(&self, selection: &str) {
        let selection = self.atom(selection);
        self.connection
            .set_selection_owner(self.window, selection, CURRENT_TIME)
            .unwrap();
        let owner = self.connection.get_selection_owner(selection).unwrap();
        assert_eq!(owner.reply().unwrap().owner, self.window);
    }

    /// Answers a program that pastes.
    fn hand_out(&self, request: &SelectionRequestEvent, text: &str) {
        self.connection
            .change_property8(
                PropMode::REPLACE,
                request.requestor,
                request.property,
                request.target,
                text.as_bytes(),
            )
            .unwrap();
        let answer = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: request.time,
            requestor: request.requestor,
            selection: request.selection,
            target: request.target,
            property: request.property,
        };
        self.connection
            .send_event(false, request.requestor, EventMask::NO_EVENT, answer)
            .unwrap();
        self.connection.flush().unwrap();
    }
}

/// Another program has copied this text and hands it out as long as `_alive`
/// is kept.
fn copied_by_another_program(text: &'static str) -> mpsc::Sender<()> {
    let (alive, is_alive) = mpsc::channel();
    let (ready, is_ready) = mpsc::channel();
    thread::spawn(move || {
        let program = Program::start();
        program.own("CLIPBOARD");
        ready.send(()).unwrap();
        while is_alive.try_recv() != Err(mpsc::TryRecvError::Disconnected) {
            if let Some(Event::SelectionRequest(request)) = program.event(PATIENCE / 100) {
                program.hand_out(&request, text);
            }
        }
    });
    is_ready.recv().unwrap();
    alive
}

#[test]
fn other_programs_see_the_text_and_the_hint() {
    with_x11("other_programs_see_the_text_and_the_hint", || {
        let mut clipboard = SystemClipboard::new().unwrap();
        let other = Program::start();
        clipboard.copy("invented \u{E4}\u{20AC}").unwrap();
        other.sees("invented \u{E4}\u{20AC}");
        let hint = other.paste("x-kde-passwordManagerHint");
        assert_eq!(hint.as_deref(), Some(&b"secret"[..]));
        let text = clipboard.read().unwrap().unwrap();
        assert_eq!(text.expose(), "invented \u{E4}\u{20AC}");

        assert!(clipboard.clear_own().unwrap());
        other.sees("");
        assert!(!clipboard.clear_own().unwrap());
    });
}

#[test]
fn the_text_of_another_program_stays() {
    with_x11("the_text_of_another_program_stays", || {
        let mut clipboard = SystemClipboard::new().unwrap();
        clipboard.copy("invented").unwrap();
        let _alive = copied_by_another_program("foreign");
        assert_eq!(clipboard.read().unwrap().unwrap().expose(), "foreign");
        assert!(!clipboard.clear_own().unwrap());
        drop(clipboard);
        assert_eq!(Program::start().text().as_deref(), Some("foreign"));
    });
}

/// A clipboard manager would keep the text beyond the end of the program.
#[test]
fn the_text_is_not_handed_over_at_the_end() {
    with_x11("the_text_is_not_handed_over_at_the_end", || {
        let manager = Program::start();
        manager.own("CLIPBOARD_MANAGER");
        let mut clipboard = SystemClipboard::new().unwrap();
        clipboard.copy("invented").unwrap();
        drop(clipboard);
        while let Some(event) = manager.event(Duration::from_millis(500)) {
            assert!(!matches!(event, Event::SelectionRequest(_)), "{event:?}");
        }
        manager.sees("");
    });
}

/// The text fields of the user interface have a connection of their own.
#[test]
fn the_text_goes_although_the_program_stays_connected() {
    with_x11("the_text_goes_although_the_program_stays_connected", || {
        let _text_field = SystemClipboard::new().unwrap();
        let mut clipboard = SystemClipboard::new().unwrap();
        clipboard.copy("invented").unwrap();
        let other = Program::start();
        other.sees("invented");
        drop(clipboard);
        other.sees("");
    });
}
