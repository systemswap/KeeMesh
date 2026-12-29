//! The clipboard.

use std::io;

use keemesh_core::secret::SecretText;

/// The clipboard, for texts that are to disappear again (SEC-10 to SEC-12).
pub trait Clipboard {
    /// Puts a secret text into the clipboard and asks clipboard managers not
    /// to keep it.
    ///
    /// # Errors
    ///
    /// The clipboard is not available.
    fn copy(&mut self, secret: &str) -> io::Result<()>;

    /// Empties the clipboard if it still holds the text of the last
    /// [`Clipboard::copy`]. Returns whether it was emptied.
    ///
    /// # Errors
    ///
    /// The clipboard is not available. It may still hold the text, so the
    /// caller tries again.
    fn clear_own(&mut self) -> io::Result<bool>;

    /// The text in the clipboard, or `None` if there is none. It can be a
    /// password, for example the master password from another program.
    ///
    /// # Errors
    ///
    /// The clipboard is not available. This is also the answer of an
    /// implementation that cannot read.
    fn read(&mut self) -> io::Result<Option<SecretText>> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// The clipboard of the system.
///
/// It is emptied on release if it still holds the own text. Otherwise the
/// text would outlive the program.
///
/// # Errors
///
/// The clipboard is not available, for example without a graphical session.
pub fn system_clipboard() -> io::Result<Box<dyn Clipboard + Send>> {
    #[cfg(any(target_os = "linux", windows))]
    return Ok(Box::new(crate::system_clipboard::SystemClipboard::new()?));
    #[cfg(not(any(target_os = "linux", windows)))]
    Err(io::ErrorKind::Unsupported.into())
}
