//! Names of files beside the database at a target.

use keemesh_core::model::{Time, Uuid};

use crate::target::Moment;

/// Longest name of a file in bytes. It is the limit of the usual file systems.
const MAX_NAME: usize = 255;

/// Stands before the random part.
const MARK: &str = "keemesh-tmp-";

/// Number of hexadecimal digits that make a temporary name unique.
const RANDOM: usize = 16;

/// A name for the new file until it takes the place of the database (SYNC-26).
///
/// It is different every time: a late request of an earlier attempt then never
/// touches the file of this one (SYNC-29b).
///
/// With `needs_extension` it ends in the same way as the name of the database (see
/// [`Capabilities::needs_extension`](crate::target::Capabilities::needs_extension)).
///
/// A target can use such a name for a file of its own that it needs for a
/// moment. If it stays behind, it is removed with the others (SYNC-28).
///
/// # Errors
///
/// [`keemesh_core::Error::NoRandomNumbers`].
pub fn temporary(database: &str, needs_extension: bool) -> keemesh_core::Result<String> {
    let random = Uuid::new_random()?;
    let digits = random.as_bytes().iter().take(RANDOM / 2);
    let digits: String = digits.map(|byte| format!("{byte:02x}")).collect();
    let form = Form::new(database, needs_extension);
    Ok(form.start + &digits + form.end)
}

/// Whether a file is a temporary one of this program for this database.
///
/// The whole form has to be right. A file that only looks similar belongs to
/// somebody else and is not touched. Both forms count at every target: the same
/// folder can be reached in several ways.
pub(super) fn is_temporary(name: &str, database: &str) -> bool {
    [false, true].into_iter().any(|needs_extension| {
        let form = Form::new(database, needs_extension);
        let random = name.strip_prefix(&form.start);
        let random = random.and_then(|rest| rest.strip_suffix(form.end));
        random.is_some_and(|random| {
            let is_digit = |byte: u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
            random.len() == RANDOM && random.bytes().all(is_digit)
        })
    })
}

/// Whether a file could be a temporary one of this program, for whichever database.
/// It is good enough to leave it out of a list, and never to delete it.
#[must_use]
pub fn looks_temporary(name: &str) -> bool {
    name.starts_with('.') && name.contains(MARK)
}

/// What the temporary names for one database have in common, before and after the
/// random part.
struct Form<'a> {
    start: String,
    end: &'a str,
}

impl<'a> Form<'a> {
    /// The dot at the start keeps the files from being copied to other devices by
    /// sync clients (SYNC-26). With the extension at the end there is no further one
    /// that is not in the name of the database.
    fn new(database: &'a str, needs_extension: bool) -> Self {
        let (stem, end, separator) = if needs_extension {
            let (stem, extension) = parts(database);
            (stem, extension, '-')
        } else {
            (database, "", '.')
        };
        let others = 2 + MARK.len() + RANDOM + end.len();
        let stem = shortened(stem, MAX_NAME.saturating_sub(others));
        Self {
            start: format!(".{stem}{separator}{MARK}"),
            end,
        }
    }
}

/// The name without its extension, and the extension with its dot. A very long one
/// is none.
fn parts(name: &str) -> (&str, &str) {
    const MAX_EXTENSION: usize = 32;
    let dot = name.rfind('.');
    let dot = dot.filter(|dot| *dot > 0 && name.len() - dot <= MAX_EXTENSION);
    name.split_at(dot.unwrap_or(name.len()))
}

/// A name under which a damaged file is kept, for example
/// `Family (unreadable 2027-01-31 14-05-59).kdbx`. It is the same in every
/// language, and the user can find it.
pub(super) fn set_aside(database: &str, now: Moment) -> String {
    let (stem, extension) = parts(database);
    let time = Time::from_unix(now.seconds()).map_or_else(String::new, |time| {
        let time = time.calendar();
        format!(
            " {:04}-{:02}-{:02} {:02}-{:02}-{:02}",
            time.year, time.month, time.day, time.hour, time.minute, time.second
        )
    });
    let end = format!(" (unreadable{time}){extension}");
    let room = MAX_NAME.saturating_sub(end.len());
    format!("{}{end}", shortened(stem, room))
}

/// The name, or its beginning if it is too long.
fn shortened(name: &str, room: usize) -> &str {
    name.get(..name.floor_char_boundary(room)).unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temporary_names() {
        for (database, needs_extension, start, end) in [
            ("Family.kdbx", false, ".Family.kdbx.keemesh-tmp-", ""),
            ("Family.kdbx", true, ".Family-keemesh-tmp-", ".kdbx"),
            ("a.b.kdbx", true, ".a.b-keemesh-tmp-", ".kdbx"),
            ("Family", true, ".Family-keemesh-tmp-", ""),
            (".kdbx", true, "..kdbx-keemesh-tmp-", ""),
            ("a.", true, ".a-keemesh-tmp-", "."),
        ] {
            let name = temporary(database, needs_extension).unwrap();
            let random = name.strip_prefix(start).unwrap();
            assert_eq!(random.strip_suffix(end).unwrap().len(), 16, "{name}");
            assert_ne!(temporary(database, needs_extension).unwrap(), name);
            assert!(is_temporary(&name, database), "{name}");
        }
    }

    #[test]
    fn a_temporary_name_is_never_too_long() {
        for name in ["a".repeat(300), "ä".repeat(150), "ä€".repeat(60)] {
            for end in ["", ".kdbx", &format!(".{}", "b".repeat(100))] {
                for needs_extension in [false, true] {
                    let name = format!("{name}{end}");
                    let temporary = temporary(&name, needs_extension).unwrap();
                    let length = temporary.len();
                    assert!((MAX_NAME - 3..=MAX_NAME).contains(&length), "{length}");
                    assert!(is_temporary(&temporary, &name));
                }
            }
        }
    }

    /// Nothing is deleted that only resembles such a file (SYNC-28).
    #[test]
    fn other_files_are_no_temporary_ones() {
        let is_it = |name: &str| is_temporary(name, "Family.kdbx");
        assert!(is_it(".Family.kdbx.keemesh-tmp-0123456789abcdef"));
        assert!(is_it(".Family-keemesh-tmp-0123456789abcdef.kdbx"));
        for name in [
            "Family.kdbx",
            "",
            ".Family.kdbx.keemesh-tmp-",
            ".Family.kdbx.keemesh-tmp-0123456789abcde",
            ".Family.kdbx.keemesh-tmp-0123456789abcdef0",
            ".Family.kdbx.keemesh-tmp-0123456789abcdeF",
            ".Family.kdbx.keemesh-tmp-0123456789abcdeg",
            ".Family.kdbx.keemesh-tmp-0123456789abcdef.kdbx",
            "Family.kdbx.keemesh-tmp-0123456789abcdef",
            ".family.kdbx.keemesh-tmp-0123456789abcdef",
            // Of another database, whose name begins or ends in the same way.
            ".Family.kdbx.kdbx.keemesh-tmp-0123456789abcdef",
            ".My Family.kdbx.keemesh-tmp-0123456789abcdef",
            ".Family.kdbx.0123456789abcdef.keemesh.tmp",
            "..Family.kdbx.keemesh-tmp-0123456789abcdef",
            ".Family-keemesh-tmp-0123456789abcdef",
            ".Family-keemesh-tmp-0123456789abcdef.kdb",
            ".Family-keemesh-tmp-0123456789abcdef.kdbx.kdbx",
            ".Family-keemesh-tmp-0123456789abcde.kdbx",
            ".Family-keemesh-tmp-0123456789abcdeF.kdbx",
            ".Family.keemesh-tmp-0123456789abcdef.kdbx",
            "Family-keemesh-tmp-0123456789abcdef.kdbx",
            ".My-Family-keemesh-tmp-0123456789abcdef.kdbx",
            ".Family.kdbx-keemesh-tmp-0123456789abcdef",
        ] {
            assert!(!is_it(name), "{name}");
        }
    }

    #[test]
    fn names_for_damaged_files() {
        let now = Moment::from_seconds(1_801_404_359);
        for (name, expected) in [
            (
                "Family.kdbx",
                "Family (unreadable 2027-01-31 14-05-59).kdbx",
            ),
            ("a.b.kdbx", "a.b (unreadable 2027-01-31 14-05-59).kdbx"),
            ("Family", "Family (unreadable 2027-01-31 14-05-59)"),
            (".kdbx", ".kdbx (unreadable 2027-01-31 14-05-59)"),
        ] {
            assert_eq!(set_aside(name, now), expected);
        }
        let long = set_aside(&format!("{}.kdbx", "ä".repeat(200)), now);
        assert!(long.len() <= MAX_NAME);
        assert!(long.ends_with(" (unreadable 2027-01-31 14-05-59).kdbx"));
    }
}
