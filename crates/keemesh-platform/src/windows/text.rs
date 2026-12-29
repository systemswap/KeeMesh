//! Texts and paths on their way to the system.

use std::{
    ffi::{OsStr, OsString},
    io,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Component, Path, PathBuf, Prefix, absolute},
};

/// From this length on, a path needs the prefix that lifts the old limit of 260
/// characters. A folder has to leave room for a short name in it.
const LONG: usize = 248;

/// A text as the system wants it, with a zero at the end.
///
/// # Errors
///
/// [`io::ErrorKind::InvalidInput`] if there is a zero in the middle. The system
/// would take what is before it for the whole text.
pub(crate) fn wide(text: impl AsRef<OsStr>) -> io::Result<Vec<u16>> {
    let mut wide: Vec<u16> = text.as_ref().encode_wide().collect();
    if wide.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    wide.push(0);
    Ok(wide)
}

/// A path as a call of the system wants it, however long it is.
///
/// # Errors
///
/// As [`wide`], and the errors of the system.
pub(crate) fn wide_path(path: &Path) -> io::Result<Vec<u16>> {
    // The prefix turns off every interpretation, so the path has to be complete.
    let whole = absolute(path)?;
    let is_long = whole.as_os_str().encode_wide().count() >= LONG;
    let prefix = whole.components().next();
    let long = match prefix {
        Some(Component::Prefix(prefix)) if is_long => match prefix.kind() {
            Prefix::Disk(_) => Some((r"\\?\", 0)),
            // One of the two backslashes in front is part of the prefix.
            Prefix::UNC(..) => Some((r"\\?\UNC", 1)),
            _ => None,
        },
        _ => None,
    };
    let Some((start, skipped)) = long else {
        return wide(whole);
    };
    let rest = wide(whole)?;
    let mut long: Vec<u16> = start.encode_utf16().collect();
    long.extend(rest.get(skipped..).unwrap_or_default());
    Ok(long)
}

/// A path without the prefix of the system, if it means the same without it.
///
/// The system answers with this prefix when it is asked where a link leads. Nobody
/// wants to read that, and the desktop does not understand it.
pub(crate) fn without_prefix(path: PathBuf) -> PathBuf {
    const SERVER: &str = r"\\?\UNC";
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return path;
    };
    let whole: Vec<u16> = path.as_os_str().encode_wide().collect();
    let (start, skipped) = match prefix.kind() {
        Prefix::VerbatimDisk(_) => (None, r"\\?\".len()),
        Prefix::VerbatimUNC(..) => (Some(u16::from(b'\\')), SERVER.len()),
        _ => return path,
    };
    let rest = whole.iter().skip(skipped).copied();
    let simple: Vec<u16> = start.into_iter().chain(rest).collect();
    let simple = PathBuf::from(OsString::from_wide(&simple));
    // Only with the prefix, a name can end with a dot or be the one of a device.
    let is_same = absolute(&simple).is_ok_and(|found| found.as_os_str() == simple.as_os_str());
    if is_same { simple } else { path }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(wide: &[u16]) -> String {
        String::from_utf16(wide).unwrap()
    }

    #[test]
    fn a_text_ends_with_a_zero_and_has_no_other_one() {
        assert_eq!(
            text(&wide("a\u{E9}\u{1F511}").unwrap()),
            "a\u{E9}\u{1F511}\0"
        );
        let error = wide("a\0b").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn a_long_path_gets_the_prefix() {
        let of = |path: &str| text(&wide_path(Path::new(path)).unwrap());
        let long = "a".repeat(100);
        assert_eq!(of(r"C:\a\..\b"), "C:\\b\0");
        assert_eq!(
            of(&format!(r"C:\{long}\x\..\{long}/{long}")),
            format!("\\\\?\\C:\\{long}\\{long}\\{long}\0")
        );
        assert_eq!(
            of(&format!(r"\\server\share\{long}\{long}\{long}")),
            format!("\\\\?\\UNC\\server\\share\\{long}\\{long}\\{long}\0")
        );
        let ready = format!(r"\\?\C:\{long}\{long}\{long}");
        assert_eq!(of(&ready), format!("{ready}\0"));
    }

    #[test]
    fn a_path_is_shown_without_the_prefix() {
        let of = |path: &str| without_prefix(path.into()).into_os_string();
        assert_eq!(of(r"\\?\C:\a\b.kdbx"), r"C:\a\b.kdbx");
        assert_eq!(of(r"\\?\C:\"), r"C:\");
        assert_eq!(of(r"\\?\UNC\server\share\b"), r"\\server\share\b");
        // Without it, these would be other files.
        for path in [
            r"\\?\C:\a.",
            r"\\?\C:\a ",
            r"\\?\C:\a/b",
            r"\\?\Volume{0}\a",
            r"C:\a",
            r"\\server\share\b",
            r"a\b",
        ] {
            assert_eq!(of(path), path);
        }
    }
}
