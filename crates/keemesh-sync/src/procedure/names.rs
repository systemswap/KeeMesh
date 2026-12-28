//! Names of files beside the database at a target.

use keemesh_core::model::{Time, Uuid};

use crate::target::Moment;

/// Longest name of a file in bytes. It is the limit of the usual file systems.
const MAX_NAME: usize = 255;

/// Stands between the name of the database and the random part.
const MARK: &str = ".keemesh-tmp-";

/// Number of hexadecimal digits that make a temporary name unique.
const RANDOM: usize = 16;

/// A name for the new file until it takes the place of the database (SYNC-26).
///
/// It is different every time: a late request of an earlier attempt then never
/// touches the file of this one (SYNC-29b).
///
/// A target can use such a name for a file of its own that it needs for a
/// moment. If it stays behind, it is removed with the others (SYNC-28).
///
/// # Errors
///
/// [`keemesh_core::Error::NoRandomNumbers`].
pub fn temporary(database: &str) -> keemesh_core::Result<String> {
    let random = Uuid::new_random()?;
    let digits = random.as_bytes().iter().take(RANDOM / 2);
    let digits: String = digits.map(|byte| format!("{byte:02x}")).collect();
    Ok(start(database) + &digits)
}

/// Whether a file is a temporary one of this program for this database.
///
/// The whole form has to be right. A file that only looks similar belongs to
/// somebody else and is not touched.
pub(super) fn is_temporary(name: &str, database: &str) -> bool {
    let random = name.strip_prefix(&start(database));
    random.is_some_and(|random| {
        let is_digit = |byte: u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
        random.len() == RANDOM && random.bytes().all(is_digit)
    })
}

/// What the temporary names for one database have in common. The dot at the
/// start keeps them from being copied to other devices by sync clients
/// (SYNC-26).
fn start(database: &str) -> String {
    let room = MAX_NAME - 1 - MARK.len() - RANDOM;
    let name = shortened(database, room);
    format!(".{name}{MARK}")
}

/// A name under which a damaged file is kept, for example
/// `Family (unreadable 2027-01-31 14-05-59).kdbx`. It is the same in every
/// language, and the user can find it.
pub(super) fn set_aside(database: &str, now: Moment) -> String {
    let (stem, extension) = match database.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
        _ => (database, String::new()),
    };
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
        let name = temporary("Family.kdbx").unwrap();
        let random = name.strip_prefix(".Family.kdbx.keemesh-tmp-").unwrap();
        assert_eq!(random.len(), 16);
        assert_ne!(temporary("Family.kdbx").unwrap(), name);
        assert!(is_temporary(&name, "Family.kdbx"));
    }

    #[test]
    fn a_temporary_name_is_never_too_long() {
        for name in ["a".repeat(300), "ä".repeat(150), "ä€".repeat(60)] {
            let temporary = temporary(&name).unwrap();
            assert!(temporary.len() <= MAX_NAME, "{}", temporary.len());
            assert!(temporary.len() > MAX_NAME - 4, "{}", temporary.len());
            assert!(is_temporary(&temporary, &name));
        }
    }

    /// Nothing is deleted that only resembles such a file (SYNC-28).
    #[test]
    fn other_files_are_no_temporary_ones() {
        let is_it = |name: &str| is_temporary(name, "Family.kdbx");
        assert!(is_it(".Family.kdbx.keemesh-tmp-0123456789abcdef"));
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
