//! What is typed into the fields for the master password (SEC-45).

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use keemesh_core::secret::{SecretBytes, SecretText};
use slint::{Model, ModelNotify, ModelTracker, SharedString};

/// A text that is overwritten when it is shortened, taken away or released.
///
/// Slint keeps the text of an ordinary field in its own memory and never
/// overwrites it, so a master password does not get there.
#[derive(Default)]
pub(crate) struct SecretInput {
    bytes: SecretBytes,
}

impl SecretInput {
    /// Appends the text of a key or of the clipboard.
    ///
    /// Returns `false` and changes nothing if the text is empty or has control
    /// characters, or if there is no memory. Slint reports keys such as F1 as
    /// characters from the private use area; they are refused as well.
    pub(crate) fn append(&mut self, text: &str) -> bool {
        let is_printable = |c: char| !c.is_control() && !('\u{e000}'..='\u{f8ff}').contains(&c);
        !text.is_empty()
            && text.chars().all(is_printable)
            && self.bytes.extend(text.as_bytes()).is_ok()
    }

    /// Removes the last character.
    pub(crate) fn erase_last(&mut self) {
        let is_start = |byte: &u8| byte & 0b1100_0000 != 0b1000_0000;
        let start = self.bytes.expose().iter().rposition(is_start);
        self.bytes.truncate(start.unwrap_or(0));
    }

    /// Removes everything.
    pub(crate) fn clear(&mut self) {
        self.bytes = SecretBytes::new();
    }

    /// The text.
    pub(crate) fn text(&self) -> &str {
        // Only complete characters are appended and removed.
        std::str::from_utf8(self.bytes.expose()).unwrap_or_default()
    }

    /// Takes the text away. The field is empty afterwards.
    pub(crate) fn take(&mut self) -> SecretText {
        SecretText::from_utf8(std::mem::take(&mut self.bytes)).unwrap_or_default()
    }
}

/// A field for the master password with what the window needs to draw it.
pub(crate) struct SecretField {
    input: Rc<RefCell<SecretInput>>,
    characters: Rc<Characters>,
}

impl SecretField {
    pub(crate) fn new() -> Self {
        let input = Rc::new(RefCell::new(SecretInput::default()));
        let characters = Rc::new(Characters {
            input: Rc::clone(&input),
            is_revealed: Cell::new(false),
            notify: ModelNotify::default(),
        });
        Self { input, characters }
    }

    /// Changes the content.
    pub(crate) fn change<T>(&self, change: impl FnOnce(&mut SecretInput) -> T) -> T {
        let result = change(&mut self.input.borrow_mut());
        if self.is_revealed() {
            self.characters.notify.reset();
        }
        result
    }

    /// Reads the content.
    pub(crate) fn with_text<T>(&self, read: impl FnOnce(&str) -> T) -> T {
        read(self.input.borrow().text())
    }

    /// Takes the content away and hides the empty field.
    pub(crate) fn take(&self) -> SecretText {
        self.reveal(false);
        self.change(SecretInput::take)
    }

    /// Overwrites the content and hides the empty field.
    pub(crate) fn clear(&self) {
        self.reveal(false);
        self.change(SecretInput::clear);
    }

    pub(crate) fn reveal(&self, is_revealed: bool) {
        if self.characters.is_revealed.replace(is_revealed) != is_revealed {
            self.characters.notify.reset();
        }
    }

    pub(crate) fn is_revealed(&self) -> bool {
        self.characters.is_revealed.get()
    }

    /// The single characters while they are revealed.
    pub(crate) fn characters(&self) -> Rc<Characters> {
        Rc::clone(&self.characters)
    }
}

/// Gives the password to the window one character at a time while it is
/// revealed.
///
/// Slint never gets the complete password as one text. It makes one short
/// text for each character that it draws, which it does not overwrite.
pub(crate) struct Characters {
    input: Rc<RefCell<SecretInput>>,
    is_revealed: Cell<bool>,
    notify: ModelNotify,
}

impl Model for Characters {
    type Data = SharedString;

    fn row_count(&self) -> usize {
        if self.is_revealed.get() {
            self.input.borrow().text().chars().count()
        } else {
            0
        }
    }

    fn row_data(&self, row: usize) -> Option<SharedString> {
        if !self.is_revealed.get() {
            return None;
        }
        self.input
            .borrow()
            .text()
            .chars()
            .nth(row)
            .map(SharedString::from)
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn characters_come_and_go_as_a_whole() {
        let mut input = SecretInput::default();
        for text in ["a", "ß", "€", "xy"] {
            assert!(input.append(text));
        }
        assert_eq!(input.text(), "aß€xy");
        for _ in 0..3 {
            input.erase_last();
        }
        assert_eq!(input.text(), "aß");
        assert_eq!(input.take().expose(), "aß");
        assert_eq!(input.text(), "");
        input.erase_last();
        assert_eq!(input.text(), "");
    }

    #[test]
    fn keys_without_a_character_are_refused() {
        let mut input = SecretInput::default();
        for key in ["", "\t", "\u{1b}", "\u{7f}", "\u{f700}", "\u{f704}", "a\nb"] {
            assert!(!input.append(key), "{key:?}");
        }
        assert_eq!(input.text(), "");
    }

    #[test]
    fn hidden_characters_are_not_given_away() {
        let field = SecretField::new();
        assert!(field.change(|input| input.append("abc")));
        let characters = field.characters();
        assert_eq!((characters.row_count(), characters.row_data(0)), (0, None));
        field.reveal(true);
        assert_eq!(characters.row_count(), 3);
        assert_eq!(characters.row_data(2), Some("c".into()));
        assert_eq!(field.take().expose(), "abc");
        assert!(!field.is_revealed());
        assert_eq!(characters.row_count(), 0);
    }
}
