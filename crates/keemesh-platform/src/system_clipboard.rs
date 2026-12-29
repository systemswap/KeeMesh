//! The clipboard of X11, Wayland and Windows (SEC-10 to SEC-12).
//!
//! Under X11 and Wayland the program that has copied a text keeps it and hands
//! it out when another one asks. The text is gone when the program ends,
//! unless a clipboard manager has taken it. Windows keeps the text itself, beyond the
//! end of the program.
//!
//! Wayland lets a program without the focus use the clipboard only through a
//! protocol for clipboard managers. Where the desktop does not have it, the
//! way leads through the X11 of the desktop, if there is one.

use std::{
    hash::{BuildHasher, RandomState},
    io,
};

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
        let before = self.own.replace(self.hasher.hash_one(secret));
        let set = without_history(self.system.set()).text(secret);
        set.map_err(|failure| {
            // Under Windows the text comes first and then what keeps it out of the
            // history. If only that has failed, the text must not stay either. If
            // nothing has happened, an earlier text can still be there.
            let is_occupied = matches!(failure, arboard::Error::ClipboardOccupied);
            if is_occupied || matches!(self.clear_own(), Ok(false)) {
                self.own = before;
            }
            error(failure)
        })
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

/// Asks everybody who keeps what was in the clipboard to leave this one out.
#[cfg(target_os = "linux")]
fn without_history(set: arboard::Set<'_>) -> arboard::Set<'_> {
    // The hint `x-kde-passwordManagerHint` for clipboard managers.
    arboard::SetExtLinux::exclude_from_history(set)
}

/// Asks everybody who keeps what was in the clipboard to leave this one out.
#[cfg(windows)]
fn without_history(set: arboard::Set<'_>) -> arboard::Set<'_> {
    use arboard::SetExtWindows;
    // Each has a mark of its own: other programs, the clipboard of other devices, and the
    // list that Windows itself shows.
    set.exclude_from_monitoring()
        .exclude_from_cloud()
        .exclude_from_history()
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

#[cfg(all(test, target_os = "linux"))]
mod tests;

#[cfg(all(test, windows))]
mod tests_windows;
