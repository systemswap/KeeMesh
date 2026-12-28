//! Colours of entries and of the database.

use crate::secret::SharedText;

/// A colour as it stands in the database.
///
/// The format asks for the form `#RRGGBB`, and an empty text means that the
/// program chooses. Other programs may write a name instead. The text is
/// therefore kept as it is, and [`Colour::rgb`] reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Colour(SharedText);

/// The names of the sixteen colours of HTML 4.01, section 6.5.
const NAMES: [(&str, [u8; 3]); 16] = [
    ("aqua", [0x00, 0xFF, 0xFF]),
    ("black", [0x00, 0x00, 0x00]),
    ("blue", [0x00, 0x00, 0xFF]),
    ("fuchsia", [0xFF, 0x00, 0xFF]),
    ("gray", [0x80, 0x80, 0x80]),
    ("green", [0x00, 0x80, 0x00]),
    ("lime", [0x00, 0xFF, 0x00]),
    ("maroon", [0x80, 0x00, 0x00]),
    ("navy", [0x00, 0x00, 0x80]),
    ("olive", [0x80, 0x80, 0x00]),
    ("purple", [0x80, 0x00, 0x80]),
    ("red", [0xFF, 0x00, 0x00]),
    ("silver", [0xC0, 0xC0, 0xC0]),
    ("teal", [0x00, 0x80, 0x80]),
    ("white", [0xFF, 0xFF, 0xFF]),
    ("yellow", [0xFF, 0xFF, 0x00]),
];

impl Colour {
    /// A colour with these parts of red, green and blue.
    #[must_use]
    pub fn from_rgb([red, green, blue]: [u8; 3]) -> Self {
        Self(SharedText::from(format!("#{red:02X}{green:02X}{blue:02X}")))
    }

    /// The text in the database.
    #[must_use]
    pub fn text(&self) -> &SharedText {
        &self.0
    }

    /// The parts of red, green and blue. `None` if the program chooses the
    /// colour or if the text says nothing that this program knows.
    #[must_use]
    pub fn rgb(&self) -> Option<[u8; 3]> {
        let text = self.0.expose().trim();
        if let Some(digits) = text.strip_prefix('#') {
            if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return None;
            }
            let [_, red, green, blue] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
            return Some([red, green, blue]);
        }
        NAMES
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(text))
            .map(|(_, rgb)| *rgb)
    }
}

impl From<SharedText> for Colour {
    /// Takes a text as it is.
    fn from(text: SharedText) -> Self {
        Self(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(text: &str) -> Option<[u8; 3]> {
        Colour::from(SharedText::from(text)).rgb()
    }

    #[test]
    fn reads_what_means_a_colour() {
        assert_eq!(rgb("#1A2B3C"), Some([0x1A, 0x2B, 0x3C]));
        assert_eq!(rgb("#1a2b3c"), Some([0x1A, 0x2B, 0x3C]));
        assert_eq!(rgb("Red"), Some([0xFF, 0, 0]));
        for text in [
            "",
            "#12345",
            "#1234567",
            "#+12345",
            "#12345€",
            "123456",
            "no",
        ] {
            assert_eq!(rgb(text), None, "{text}");
        }
    }

    #[test]
    fn writes_the_form_of_the_format() {
        let colour = Colour::from_rgb([0x0A, 0xB0, 0xFF]);
        assert_eq!(colour.text().expose(), "#0AB0FF");
        assert_eq!(colour.rgb(), Some([0x0A, 0xB0, 0xFF]));
    }
}
