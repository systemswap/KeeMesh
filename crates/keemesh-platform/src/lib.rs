//! Interfaces of KeeMesh to the operating system and their implementations.
//!
//! Every capability is a trait, so that the application logic can be tested
//! without a real system.

use std::{io, path::PathBuf};

/// The folders of the program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    /// For the configuration of this device.
    pub config: PathBuf,
    /// For databases that the user has not put anywhere else.
    pub data: PathBuf,
}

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
    /// The clipboard is not available.
    fn clear_own(&mut self) -> io::Result<bool>;
}
