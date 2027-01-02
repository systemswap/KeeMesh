//! How much of a text the window gets.
//!
//! The window lays out every character of a text whenever it draws it, also what is cut
//! off at the edge, and keeps some kilobytes for every line. A file of a few kilobytes can
//! hold texts of hundreds of megabytes. Without a limit it would keep the window busy for
//! minutes and take more memory than there is (KDBX-07, TEST-31).
//!
//! This is only for what is shown. Whatever is copied, edited or saved is the whole text.

use std::borrow::Cow;

/// Most characters of a text that stands in one line, such as a title, a name or a path.
/// No window is that wide.
pub(crate) const LINE: usize = 500;

/// Most characters of a text in several lines.
pub(crate) const TEXT: usize = 20_000;

/// Most rows of a list whose rows are all drawn, also those that are not in sight.
pub(crate) const ROWS: usize = 1000;

/// Stands for what is left out.
pub(crate) const REST: &str = "…";

/// The text, or its beginning if it has more than `most` characters.
pub(crate) fn beginning(text: &str, most: usize) -> Cow<'_, str> {
    let end = text.char_indices().nth(most);
    match end.and_then(|(end, _)| text.get(..end)) {
        Some(beginning) => format!("{beginning}{REST}").into(),
        None => text.into(),
    }
}

/// The room on a page that shows all texts of an entry at the same time.
///
/// A usual entry never fills it. If it is full, every further text still gets a line, so
/// that nothing is missing without a sign.
#[derive(Debug)]
pub(crate) struct Room {
    left: usize,
}

impl Room {
    /// An empty page.
    pub(crate) fn new() -> Self {
        Self { left: 5 * TEXT }
    }

    /// As much of a text as still finds room.
    pub(crate) fn take<'a>(&mut self, text: &'a str) -> Cow<'a, str> {
        let shown = beginning(text, self.left.clamp(LINE, TEXT));
        self.left = self.left.saturating_sub(shown.chars().count());
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_long_text_is_shortened() {
        for (text, most, shown) in [
            ("", 0, ""),
            ("", 3, ""),
            ("abc", 3, "abc"),
            ("abcd", 3, "abc…"),
            ("äöüß", 4, "äöüß"),
            ("äöüß", 3, "äöü…"),
            ("a", 0, "…"),
        ] {
            assert_eq!(beginning(text, most), shown, "{text} {most}");
        }
    }

    #[test]
    fn a_full_page_still_has_a_line_for_every_text() {
        let mut room = Room::new();
        let (short, long) = ("x".repeat(LINE), "x".repeat(2 * TEXT));
        let mut lengths = Vec::new();
        for _ in 0..8 {
            lengths.push(room.take(&long).chars().count() - 1);
            assert_eq!(room.take(&short), short);
        }
        assert_eq!(lengths[..4], [TEXT; 4]);
        assert!(lengths[4] < TEXT);
        assert_eq!(lengths[6..], [LINE; 2]);
    }
}
