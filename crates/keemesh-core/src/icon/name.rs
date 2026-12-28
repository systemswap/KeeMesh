//! Names of icons (ICON-12).

use unicode_normalization::UnicodeNormalization;

/// Longest name of an icon in characters.
pub const MAX_NAME_LENGTH: usize = 64;

/// The name that is suggested for an icon from this file: the name of the
/// file without folders and without its extension. It can be empty.
#[must_use]
pub fn name_from_file(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
    let name = match name.rsplit_once('.') {
        // A name that begins with a dot has no extension.
        Some((name, _)) if !name.is_empty() => name,
        _ => name,
    };
    clean_name(name)
}

/// A name without what a name must not contain: control characters are
/// removed, white space at both ends as well, and everything behind the
/// character number [`MAX_NAME_LENGTH`].
///
/// Letters with accents are written as one character where that is possible.
/// Some systems hand out file names in which they are two.
#[must_use]
pub fn clean_name(name: &str) -> String {
    let name = name.nfc().filter(|character| !character.is_control());
    // White space in front does not count for the length.
    let name = name.skip_while(|character| character.is_whitespace());
    let mut name: String = name.take(MAX_NAME_LENGTH).collect();
    name.truncate(name.trim_end().len());
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_files() {
        for (path, name) in [
            ("Bank.png", "Bank"),
            ("my.bank.JPG", "my.bank"),
            ("/some/folder/Shop 1.jpeg", "Shop 1"),
            ("C:\\Pictures\\Shop.png", "Shop"),
            ("no extension", "no extension"),
            (".hidden", ".hidden"),
            (".hidden.png", ".hidden"),
            ("folder.d/", ""),
            ("", ""),
            (".", "."),
            ("Bu\u{308}cher.png", "Bücher"),
            ("two\nlines\u{7F}.png", "twolines"),
            ("  .png", ""),
        ] {
            assert_eq!(name_from_file(path), name, "{path:?}");
        }
    }

    #[test]
    fn names_have_a_length() {
        let long = "ä".repeat(65);
        assert_eq!(clean_name(&long), "ä".repeat(64));
        assert_eq!(clean_name(&"a\u{308}".repeat(65)), long[..128]);
        assert_eq!(
            clean_name(&format!("  {}  x", "a".repeat(63))),
            "a".repeat(63)
        );
        assert_eq!(clean_name(" \t\u{0}a b\u{85} "), "a b");
        for name in ["x", "", "a b", &"y".repeat(64)] {
            assert_eq!(clean_name(name), name);
        }
    }
}
