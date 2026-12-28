//! Names of files and folders on a server, and paths made of them.
//!
//! A name is only ever one piece of a path. What could be more than that, or
//! could stand for another file than the one that it looks like, is no name: it
//! neither goes to the server nor comes from there.

/// Longest name in units of UTF-16. No file system in use allows more.
const MAX_NAME: usize = 255;

/// Characters that a server for Windows allows in no name ([MS-FSCC], section
/// 2.1.5). Two of them separate folders, a colon would name another stream of
/// the same file, and the others stand for any characters in a search.
///
/// A server can offer a file with such a character under a replacement. That one
/// is used as it is.
const FORBIDDEN: [char; 9] = ['"', '*', '/', ':', '<', '>', '?', '\\', '|'];

/// Whether this can be the name of a file or folder.
///
/// A dot or a space at the end is refused. Windows leaves them out, so the name
/// would stand for another file there.
pub(super) fn is_name(name: &str) -> bool {
    let is_right = |c: char| !c.is_control() && !FORBIDDEN.contains(&c);
    !name.is_empty()
        && !name.ends_with(['.', ' '])
        && name.encode_utf16().count() <= MAX_NAME
        && name.chars().all(is_right)
}

/// The path of a file or folder below the share, as it is sent to a server.
///
/// It is empty for the share itself. Returns `None` if one of the names is none.
pub(super) fn path<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let mut path = String::new();
    for name in names {
        if !is_name(name) {
            return None;
        }
        if !path.is_empty() {
            path.push('\\');
        }
        path.push_str(name);
    }
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_a_name() {
        let longest = "ä".repeat(255);
        for name in [
            "a.kdbx",
            ".a.kdbx.keemesh-tmp-0123456789abcdef",
            "Müsli & Söhne (2).kdbx",
            "a  b",
            " a",
            "..a",
            "...a",
            "a;b,c=d+e[f]{g}'h'%20#!$@^`~",
            "日本語",
            // What servers put in the place of a colon.
            "a\u{F022}b",
            &longest,
        ] {
            assert!(is_name(name), "{name:?}");
        }
    }

    #[test]
    fn what_is_none() {
        let too_long = "a".repeat(256);
        // Two units each.
        let pairs = "\u{1F511}".repeat(128);
        for name in [
            "", ".", "..", "...", "a.", "a ", " ", "a. ", "a/b", "a\\b", "..\\a", "a:b", "a*",
            "a?", "<a", "a>", "a|b", "\"a\"", "a\0", "a\nb", "\u{1}", "a\u{7F}", &too_long, &pairs,
        ] {
            assert!(!is_name(name), "{name:?}");
        }
        assert!(is_name(&"\u{1F511}".repeat(127)));
    }

    #[test]
    fn paths() {
        assert_eq!(path([]).as_deref(), Some(""));
        assert_eq!(path(["a.kdbx"]).as_deref(), Some("a.kdbx"));
        assert_eq!(path(["a", "b c", "d"]).as_deref(), Some("a\\b c\\d"));
        for wrong in ["", "..", "a\\b", "a/b", "a:b"] {
            assert_eq!(path([wrong]), None);
            assert_eq!(path(["a", wrong]), None);
            assert_eq!(path([wrong, "a"]), None);
        }
    }
}
