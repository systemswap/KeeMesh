//! The versions of files as WebDAV knows them: the ETag (RFC 9110, section
//! 8.8.3).

use crate::target::Version;

/// Longest identifier that is remembered. The usual ones have less than 100
/// characters.
const MAX_LENGTH: usize = 1024;

/// Reads an ETag. The mark `W/` says that it is weak.
///
/// An identifier that is not written as the standard demands counts as weak: it
/// tells a change, but it is never sent as a condition. A server that writes it in
/// its own way can read it in its own way too, and a condition that it does not
/// understand could be passed over.
pub(super) fn parse(text: &str) -> Option<Version> {
    let text = text.trim_matches(|c: char| c.is_ascii_whitespace());
    let (value, is_weak) = match text.strip_prefix("W/") {
        Some(value) => (value, true),
        None => (text, false),
    };
    let is_usual = (1..=MAX_LENGTH).contains(&value.len());
    is_usual.then(|| Version {
        value: value.to_owned(),
        is_weak: is_weak || !is_well_formed(value),
    })
}

/// Whether a condition with this version can be sent.
pub(super) fn is_condition(version: &Version) -> bool {
    !version.is_weak && is_well_formed(&version.value)
}

/// Quotation marks at both ends, and between them only visible characters
/// without another quotation mark. Bytes beyond ASCII are allowed, but not every
/// program sends them back unchanged.
fn is_well_formed(value: &str) -> bool {
    let inner = value
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'));
    inner.is_some_and(|inner| inner.bytes().all(|byte| matches!(byte, 0x21 | 0x23..=0x7E)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        for (text, expected) in [
            ("\"5f-18a\"", Some(("\"5f-18a\"", false))),
            (" \"5f-18a\"\n", Some(("\"5f-18a\"", false))),
            ("W/\"5f-18a\"", Some(("\"5f-18a\"", true))),
            ("\"\"", Some(("\"\"", false))),
            // Not as the standard demands.
            ("5f-18a", Some(("5f-18a", true))),
            ("\"5f 18a\"", Some(("\"5f 18a\"", true))),
            ("\"5f\"18a\"", Some(("\"5f\"18a\"", true))),
            ("\"5f\r\nX: y\"", Some(("\"5f\r\nX: y\"", true))),
            ("\"ä\"", Some(("\"ä\"", true))),
            ("\"", Some(("\"", true))),
            ("w/\"5f\"", Some(("w/\"5f\"", true))),
            ("", None),
            ("W/", None),
        ] {
            let version = parse(text);
            let found = version.as_ref().map(|it| (it.value.as_str(), it.is_weak));
            assert_eq!(found, expected, "{text:?}");
            let is_condition = version.as_ref().is_some_and(is_condition);
            assert_eq!(is_condition, expected.is_some_and(|(_, weak)| !weak));
        }
        assert!(parse(&"a".repeat(MAX_LENGTH)).is_some());
        assert!(parse(&"a".repeat(MAX_LENGTH + 1)).is_none());
    }

    /// A version comes back from the configuration, which anybody can change.
    #[test]
    fn a_version_that_would_break_the_request_is_no_condition() {
        let version = Version {
            value: "\"5f\"\r\nOverwrite: T".to_owned(),
            is_weak: false,
        };
        assert!(!is_condition(&version));
    }
}
