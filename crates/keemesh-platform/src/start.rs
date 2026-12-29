//! What a program can say before it has a window, or when it gets none (REL-01).

/// Makes sure that what the program prints can be read where it was started.
///
/// Under Windows a program with windows has no terminal. If it was started in one, it is
/// connected to it, and ends with it from then on. So this is only for a program that is
/// about to end. Elsewhere there is nothing to do.
pub fn attach_terminal() {
    #[cfg(windows)]
    crate::windows::attach_terminal();
}

/// Tells the user why there is no window, where nobody would read it in a terminal. Waits until
/// they have closed the message.
///
/// Elsewhere the desktop keeps what a program prints, so nothing happens there.
pub fn show_failure(title: &str, text: &str) {
    #[cfg(windows)]
    crate::windows::show_failure(title, text);
    #[cfg(not(windows))]
    let _ = (title, text);
}
