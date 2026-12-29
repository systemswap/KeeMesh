//! The clipboard of Windows as other programs see it.
//!
//! There is only one, so this is a single test. It leaves the clipboard empty.

use std::{sync::mpsc::channel, thread};

use windows::{
    Win32::{
        System::DataExchange::{
            CloseClipboard, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW,
        },
        UI::WindowsAndMessaging::{CreateWindowExW, WINDOW_EX_STYLE, WS_POPUP},
    },
    core::{PCWSTR, w},
};

use super::*;
use crate::testing::skip;

/// Whether the content of the clipboard has a mark of this kind.
#[allow(unsafe_code)]
fn has(mark: PCWSTR) -> bool {
    // SAFETY: The names are constants that end with a zero.
    unsafe { IsClipboardFormatAvailable(RegisterClipboardFormatW(mark)).is_ok() }
}

/// Opens the clipboard as a program with a window does.
#[allow(unsafe_code)]
fn clipboard_of_somebody() -> bool {
    // SAFETY: The class is one of the system, and the call takes only constants.
    unsafe {
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            None,
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        );
        window.is_ok_and(|window| OpenClipboard(Some(window)).is_ok())
    }
}

#[test]
fn a_text_is_marked_and_only_the_own_one_is_taken_away() {
    let mut clipboard = SystemClipboard::new().unwrap();
    if clipboard.copy("invented \u{E9}\u{1F511}").is_err() {
        return skip(
            "the clipboard",
            "there is no desktop, or somebody else uses it",
        );
    }
    let text = |clipboard: &mut SystemClipboard| {
        let found = clipboard.read().unwrap();
        found.map(|text| text.expose().to_owned())
    };
    assert_eq!(
        text(&mut clipboard).as_deref(),
        Some("invented \u{E9}\u{1F511}")
    );
    for mark in [
        w!("ExcludeClipboardContentFromMonitorProcessing"),
        w!("CanIncludeInClipboardHistory"),
        w!("CanUploadToCloudClipboard"),
    ] {
        assert!(has(mark));
    }
    assert!(clipboard.clear_own().unwrap());
    assert_eq!(text(&mut clipboard), None);
    assert!(!clipboard.clear_own().unwrap());

    // Another program has copied something in the meantime.
    clipboard.copy("invented").unwrap();
    let mut other = arboard::Clipboard::new().unwrap();
    other.set_text("other").unwrap();
    assert!(!clipboard.clear_own().unwrap());
    assert_eq!(text(&mut clipboard).as_deref(), Some("other"));

    // Somebody else has it open. What was copied before is not forgotten.
    clipboard.copy("before").unwrap();
    let ((opened, is_open), (close, is_closing)) = (channel(), channel::<()>());
    let somebody = thread::spawn(move || {
        let open = clipboard_of_somebody();
        opened.send(open).unwrap();
        let _ = is_closing.recv();
        // SAFETY: The call has no conditions. It ends what this thread has begun.
        #[allow(unsafe_code)]
        let _ = unsafe { CloseClipboard() };
    });
    if is_open.recv().unwrap() {
        let error = clipboard.copy("invented").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::ResourceBusy);
    }
    drop(close);
    somebody.join().unwrap();
    assert!(clipboard.clear_own().unwrap());

    // At the end of the program nothing of it stays.
    clipboard.copy("invented").unwrap();
    drop(clipboard);
    assert!(other.get_text().is_err());
}
