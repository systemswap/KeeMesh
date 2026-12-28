//! Which characters XML can hold, and how they are written.
//!
//! The rules are those of "Extensible Markup Language (XML) 1.0", fifth
//! edition; the numbers in brackets are those of its productions.

use crate::{error::Result, secret::SecretBytes};

/// Whether a character can stand in a document at all [2]. The others cannot
/// be written as a character reference either.
pub(super) fn is_allowed(character: char) -> bool {
    matches!(character,
        '\t' | '\n' | '\r'
        | ' '..='\u{D7FF}'
        | '\u{E000}'..='\u{FFFD}'
        | '\u{10000}'..='\u{10FFFF}')
}

/// Whether a text consists only of characters that XML can hold.
pub(super) fn are_allowed(text: &str) -> bool {
    // Nearly every text consists of ASCII, for which a look at the bytes is
    // much faster than decoding.
    let suspicious = |byte: u8| byte < b' ' || byte == 0xEF;
    !text.bytes().any(suspicious) || text.chars().all(is_allowed)
}

/// Whether this is white space for XML [3].
pub(super) fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r')
}

/// Whether there is nothing but white space.
pub(super) fn is_blank(text: &str) -> bool {
    text.bytes().all(is_space)
}

/// Whether this can be the name of an element or an attribute [5].
pub(super) fn is_name(text: &str) -> bool {
    let mut characters = text.chars();
    characters.next().is_some_and(is_name_start) && characters.all(is_in_name)
}

/// [4]
fn is_name_start(character: char) -> bool {
    matches!(character,
        ':' | '_' | 'A'..='Z' | 'a'..='z'
        | '\u{C0}'..='\u{D6}'
        | '\u{D8}'..='\u{F6}'
        | '\u{F8}'..='\u{2FF}'
        | '\u{370}'..='\u{37D}'
        | '\u{37F}'..='\u{1FFF}'
        | '\u{200C}'..='\u{200D}'
        | '\u{2070}'..='\u{218F}'
        | '\u{2C00}'..='\u{2FEF}'
        | '\u{3001}'..='\u{D7FF}'
        | '\u{F900}'..='\u{FDCF}'
        | '\u{FDF0}'..='\u{FFFD}'
        | '\u{10000}'..='\u{EFFFF}')
}

/// [4a]
fn is_in_name(character: char) -> bool {
    is_name_start(character)
        || matches!(character,
            '-' | '.' | '0'..='9'
            | '\u{B7}'
            | '\u{300}'..='\u{36F}'
            | '\u{203F}'..='\u{2040}')
}

/// The character that a reference such as `&amp;` or `&#xE4;` stands for,
/// given without `&` and `;`. `None` for every entity that is not one of the
/// five predefined ones [66], [68]: they would have to be defined in a
/// document type, which is never read.
pub(super) fn referenced(name: &str) -> Option<char> {
    let Some(number) = name.strip_prefix('#') else {
        return match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => None,
        };
    };
    let (digits, radix) = match number.strip_prefix('x') {
        Some(digits) => (digits, 16),
        None => (number, 10),
    };
    if !digits.chars().all(|digit| digit.is_digit(radix)) {
        return None;
    }
    let number = u32::from_str_radix(digits, radix).ok()?;
    char::from_u32(number).filter(|character| is_allowed(*character))
}

/// Appends a text with the line ends that XML prescribes for every reader
/// (section 2.11): a carriage return, alone or in front of a line feed,
/// becomes a line feed.
pub(super) fn append_with_line_ends(text: &str, out: &mut SecretBytes) -> Result<()> {
    let mut parts = text.split('\r');
    out.extend(parts.next().unwrap_or_default().as_bytes())?;
    for part in parts {
        out.extend(b"\n")?;
        out.extend(part.strip_prefix('\n').unwrap_or(part).as_bytes())?;
    }
    Ok(())
}

/// Appends a text as content of an element. Characters that XML cannot hold
/// are left out.
pub(super) fn append_text(text: &str, out: &mut SecretBytes) -> Result<()> {
    append_escaped(text, out, |byte| match byte {
        b'&' => Some(b"&amp;"),
        b'<' => Some(b"&lt;"),
        // Only necessary behind `]]`, but nobody has to know that.
        b'>' => Some(b"&gt;"),
        // A reader would turn it into a line feed.
        b'\r' => Some(b"&#xD;"),
        _ => None,
    })
}

/// Appends a text as the whole value of an element. Characters that XML
/// cannot hold are left out.
///
/// The original takes a value of nothing but white space for formatting and
/// reads it as empty, also if it is written with character references. In a
/// CDATA section [18] it reads the white space as it is. A carriage return
/// has no place there, because every reader would turn it into a line feed.
pub(super) fn append_value(text: &str, out: &mut SecretBytes) -> Result<()> {
    if text.is_empty() || !is_blank(text) {
        return append_text(text, out);
    }
    for (index, run) in text.split('\r').enumerate() {
        if index > 0 {
            out.extend(b"&#xD;")?;
        }
        if !run.is_empty() {
            out.extend(b"<![CDATA[")?;
            out.extend(run.as_bytes())?;
            out.extend(b"]]>")?;
        }
    }
    Ok(())
}

/// Appends a text as value of an attribute between double quotes. Characters
/// that XML cannot hold are left out.
pub(super) fn append_attribute(text: &str, out: &mut SecretBytes) -> Result<()> {
    append_escaped(text, out, |byte| match byte {
        b'&' => Some(b"&amp;"),
        b'<' => Some(b"&lt;"),
        b'>' => Some(b"&gt;"),
        b'"' => Some(b"&quot;"),
        // A reader would turn them into blanks.
        b'\t' => Some(b"&#x9;"),
        b'\n' => Some(b"&#xA;"),
        b'\r' => Some(b"&#xD;"),
        _ => None,
    })
}

fn append_escaped(
    text: &str,
    out: &mut SecretBytes,
    replacement: impl Fn(u8) -> Option<&'static [u8]>,
) -> Result<()> {
    if are_allowed(text) {
        return append_replaced(text, out, replacement);
    }
    text.split(|character| !is_allowed(character))
        .try_for_each(|part| append_replaced(part, out, &replacement))
}

fn append_replaced(
    text: &str,
    out: &mut SecretBytes,
    replacement: impl Fn(u8) -> Option<&'static [u8]>,
) -> Result<()> {
    let mut rest = text.as_bytes();
    while let Some(at) = rest.iter().position(|byte| replacement(*byte).is_some()) {
        let (before, from) = rest.split_at(at);
        out.extend(before)?;
        let Some((byte, behind)) = from.split_first() else {
            break;
        };
        out.extend(replacement(*byte).unwrap_or_default())?;
        rest = behind;
    }
    out.extend(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(append: impl Fn(&mut SecretBytes) -> Result<()>) -> String {
        let mut out = SecretBytes::new();
        append(&mut out).unwrap();
        String::from_utf8(out.expose().to_vec()).unwrap()
    }

    #[test]
    fn characters_that_xml_can_hold() {
        for allowed in ["", "a\t\r\n ä€\u{7F}\u{FFFD}\u{10FFFF}\u{E000}\u{FEFF}"] {
            assert!(are_allowed(allowed));
        }
        for character in [
            '\0', '\u{1}', '\u{8}', '\u{B}', '\u{1F}', '\u{FFFE}', '\u{FFFF}',
        ] {
            assert!(!is_allowed(character));
            assert!(!are_allowed(&format!("a{character}b")), "{character:?}");
        }
        for character in ['\u{0}'..='\u{FFFF}', '\u{1FFF0}'..='\u{20010}']
            .into_iter()
            .flatten()
        {
            assert_eq!(are_allowed(&character.to_string()), is_allowed(character));
        }
    }

    #[test]
    fn names() {
        for name in ["a", "_", "x:y", "Ä1", "a-b.c", "\u{3042}", "\u{10000}"] {
            assert!(is_name(name), "{name}");
        }
        for name in [
            "", "1a", "-a", ".a", "a b", "a<", "a=", "a/", "\u{2190}", "a\u{D7}", "\u{300}",
        ] {
            assert!(!is_name(name), "{name}");
        }
    }

    #[test]
    fn references() {
        for (name, character) in [
            ("amp", '&'),
            ("lt", '<'),
            ("gt", '>'),
            ("quot", '"'),
            ("apos", '\''),
            ("#65", 'A'),
            ("#x41", 'A'),
            ("#x00000000041", 'A'),
            ("#xD", '\r'),
            ("#x1F600", '\u{1F600}'),
        ] {
            assert_eq!(referenced(name), Some(character), "{name}");
        }
        for name in [
            "",
            "nbsp",
            "AMP",
            "#",
            "#x",
            "#X41",
            "#+65",
            "#x+41",
            "#-1",
            "#6A",
            "#0",
            "#1",
            "#xD800",
            "#xFFFE",
            "#x110000",
            "#99999999999999999999",
            " amp",
        ] {
            assert_eq!(referenced(name), None, "{name}");
        }
    }

    #[test]
    fn line_ends() {
        for (text, expected) in [
            ("", ""),
            ("\r", "\n"),
            ("\r\n", "\n"),
            ("\n\r", "\n\n"),
            ("a\r\r\nb\rc\nd\r\n", "a\n\nb\nc\nd\n"),
        ] {
            assert_eq!(written(|out| append_with_line_ends(text, out)), expected);
        }
    }

    #[test]
    fn escaping() {
        let text = "a&b<c>d\"e'f\tg\nh\ri]]>";
        assert_eq!(
            written(|out| append_text(text, out)),
            "a&amp;b&lt;c&gt;d\"e'f\tg\nh&#xD;i]]&gt;"
        );
        assert_eq!(
            written(|out| append_attribute(text, out)),
            "a&amp;b&lt;c&gt;d&quot;e'f&#x9;g&#xA;h&#xD;i]]&gt;"
        );
        assert_eq!(written(|out| append_text("&", out)), "&amp;");
        assert_eq!(written(|out| append_text("", out)), "");
    }

    #[test]
    fn values_of_nothing_but_white_space() {
        for (text, expected) in [
            ("", ""),
            (" a ", " a "),
            ("\u{A0}", "\u{A0}"),
            ("  ", "<![CDATA[  ]]>"),
            ("\n\t ", "<![CDATA[\n\t ]]>"),
            ("\r", "&#xD;"),
            (" \r\n", "<![CDATA[ ]]>&#xD;<![CDATA[\n]]>"),
        ] {
            assert_eq!(written(|out| append_value(text, out)), expected);
        }
    }

    #[test]
    fn what_xml_cannot_hold_is_left_out() {
        let text = "\u{0}a\u{1}\u{2}&\u{FFFF}ä\u{1F}";
        assert_eq!(written(|out| append_text(text, out)), "a&amp;ä");
        assert_eq!(written(|out| append_attribute(text, out)), "a&amp;ä");
    }
}
