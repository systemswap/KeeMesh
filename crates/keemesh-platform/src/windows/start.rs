//! A program without a console that has something to say all the same.

use windows::{
    Win32::{
        System::Console::{
            ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
        },
        UI::WindowsAndMessaging::{MB_ICONERROR, MB_SETFOREGROUND, MessageBoxW},
    },
    core::PCWSTR,
};

use super::wide;

/// Writes to the console from which the program was started, if there is one.
///
/// From then on the program ends when that window is closed, so this is only for a program
/// that is about to end.
pub(crate) fn attach_terminal() {
    // What leads to a file or to another program has to stay as it is.
    // SAFETY: The calls take numbers and have no conditions.
    #[allow(unsafe_code)]
    unsafe {
        let leads_somewhere = |which| GetStdHandle(which).is_ok_and(|handle| !handle.is_invalid());
        if !leads_somewhere(STD_OUTPUT_HANDLE) && !leads_somewhere(STD_ERROR_HANDLE) {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

/// Shows a message and waits until the user has closed it.
pub(crate) fn show_failure(title: &str, text: &str) {
    // A zero would end the text too early, and it stands for nothing anyway.
    let wide = |text: &str| wide(text.replace('\0', " ")).unwrap_or_else(|_| vec![0]);
    let (title, text) = (wide(title), wide(text));
    let style = MB_ICONERROR | MB_SETFOREGROUND;
    // SAFETY: Both texts end with a zero and live until the end of the call.
    #[allow(unsafe_code)]
    unsafe {
        MessageBoxW(None, PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), style);
    }
}
