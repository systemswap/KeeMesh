//! The clipboard of X11 and Wayland (SEC-10 to SEC-12).
//!
//! Under both systems the program that has copied a text keeps it and hands
//! it out when another one asks. The text is gone when the program ends,
//! unless a clipboard manager has taken it.
//!
//! Wayland lets a program without the focus use the clipboard only through a
//! protocol for clipboard managers. Where the desktop does not have it, the
//! way leads through the X11 of the desktop, if there is one.

use std::{
    hash::{BuildHasher, RandomState},
    io,
};

use arboard::SetExtLinux;
use keemesh_core::secret::SecretText;

use crate::Clipboard;

/// The clipboard of the system.
pub(crate) struct SystemClipboard {
    system: arboard::Clipboard,
    /// Recognises the own text without being a copy of it.
    own: Option<u64>,
    hasher: RandomState,
}

impl SystemClipboard {
    /// Connects to the clipboard.
    pub(crate) fn new() -> io::Result<Self> {
        Ok(Self {
            system: arboard::Clipboard::new().map_err(error)?,
            own: None,
            hasher: RandomState::new(),
        })
    }
}

impl Clipboard for SystemClipboard {
    fn copy(&mut self, secret: &str) -> io::Result<()> {
        // The hint `x-kde-passwordManagerHint` asks clipboard managers to
        // leave the text alone.
        let set = self.system.set().exclude_from_history();
        set.text(secret).map_err(error)?;
        self.own = Some(self.hasher.hash_one(secret));
        Ok(())
    }

    fn clear_own(&mut self) -> io::Result<bool> {
        let Some(own) = self.own else {
            return Ok(false);
        };
        let text = self.read()?;
        let is_own = text.is_some_and(|text| self.hasher.hash_one(text.expose()) == own);
        if is_own {
            self.system.clear().map_err(error)?;
        }
        self.own = None;
        Ok(is_own)
    }

    fn read(&mut self) -> io::Result<Option<SecretText>> {
        match self.system.get_text() {
            Ok(text) => Ok(Some(SecretText::from(text))),
            // Empty, a picture, or bytes that are no text.
            Err(arboard::Error::ContentNotAvailable | arboard::Error::ConversionFailure) => {
                Ok(None)
            }
            Err(other) => Err(error(other)),
        }
    }
}

impl Drop for SystemClipboard {
    /// The library hands out the text beyond this: under Wayland until the
    /// program ends, under X11 as long as the program has another connection
    /// to the clipboard, for example that of a text field.
    fn drop(&mut self) {
        let _ = self.clear_own();
    }
}

/// Keeps the kind of an error and drops its text, which comes from a library.
#[allow(clippy::needless_pass_by_value)]
fn error(error: arboard::Error) -> io::Error {
    match error {
        arboard::Error::ClipboardOccupied => io::ErrorKind::ResourceBusy.into(),
        arboard::Error::ClipboardNotSupported => io::ErrorKind::Unsupported.into(),
        _ => io::ErrorKind::Other.into(),
    }
}

#[cfg(test)]
mod tests;
