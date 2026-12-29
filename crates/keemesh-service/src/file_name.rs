//! Names of database files that are possible on Windows, Linux and Android alike,
//! because the same file goes to all of them (DB-11).
//!
//! The rules are the same on every device, also where the system itself would allow
//! more. They are for files that the program creates. One that is there already is
//! used with every name.

use std::{
    ffi::OsStr,
    path::{Component, Path, PathBuf},
};

pub use keemesh_sync::names::FORBIDDEN;
use keemesh_sync::names::is_forbidden;

use crate::storage::MAX_NAME;

/// The extension of a database, with its dot.
pub const EXTENSION: &str = ".kdbx";

/// Names that Windows keeps for devices.
const DEVICES: [&str; 4] = ["CON", "PRN", "AUX", "NUL"];

/// The same with one digit behind them.
const NUMBERED_DEVICES: [&str; 2] = ["COM", "LPT"];

/// For Windows, these are digits as well.
const RAISED_DIGITS: [char; 3] = ['¹', '²', '³'];

/// Suggested if nothing is left of a name. It is the same in every language.
const NAMELESS: &str = "KeeMesh";

/// Why a file cannot have a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameProblem {
    /// There is no name, only a folder.
    Missing,
    /// It is no text, or a part of it was lost when it was made one.
    Unreadable,
    /// It contains characters that are not possible.
    Characters {
        /// Those of [`FORBIDDEN`], each one once, in the order of the name.
        found: Vec<char>,
        /// Whether there are control characters as well. They cannot be shown.
        has_control: bool,
    },
    /// It begins with a space.
    SpaceAtStart,
    /// It ends in a space.
    SpaceAtEnd,
    /// It ends in a dot.
    DotAtEnd,
    /// Windows keeps the name for a device. This is the part before the first dot.
    Reserved(String),
    /// It has more than 255 bytes.
    TooLong,
}

impl NameProblem {
    /// A fixed name for the user interface, which has the text for it.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Missing => "file-name-missing",
            Self::Unreadable => "file-name-unreadable",
            Self::Characters { found, has_control } => match (found.is_empty(), has_control) {
                (_, false) => "file-name-characters",
                (true, true) => "file-name-control",
                (false, true) => "file-name-characters-and-control",
            },
            Self::SpaceAtStart => "file-name-space-at-start",
            Self::SpaceAtEnd => "file-name-space-at-end",
            Self::DotAtEnd => "file-name-dot-at-end",
            Self::Reserved(_) => "file-name-reserved",
            Self::TooLong => "file-name-too-long",
        }
    }

    /// What the text has to name: the characters that were found, or the name of the
    /// device. Empty for everything else.
    #[must_use]
    pub fn detail(&self) -> String {
        match self {
            Self::Characters { found, .. } => listed(found),
            Self::Reserved(name) => name.clone(),
            _ => String::new(),
        }
    }
}

/// Characters one after the other, with a space between them.
#[must_use]
pub fn listed(characters: &[char]) -> String {
    let texts: Vec<String> = characters.iter().map(char::to_string).collect();
    texts.join(" ")
}

/// The path with the extension of a database, if it has none.
#[must_use]
pub fn with_extension(mut file: PathBuf) -> PathBuf {
    if file.extension().is_none() {
        file.set_extension(EXTENSION.trim_start_matches('.'));
    }
    file
}

/// Checks the name of a file. The folders before it are not looked at: they are
/// there already, or the file cannot be written.
///
/// # Errors
///
/// What is wrong with the name. If there is more than one thing, it is one of them.
pub fn check(file: &Path) -> Result<(), NameProblem> {
    let name = name_of(file).ok_or(NameProblem::Missing)?;
    check_text(name.to_str().ok_or(NameProblem::Unreadable)?)
}

/// The name of a file without the folders.
///
/// For Windows, `a:b` is the file `b` on the drive `a`, in whatever folder a program
/// has used there last. Nobody means that, and the name can be one for a server. So
/// the colon stays a part of it here, and is found as a character that is not
/// possible.
fn name_of(file: &Path) -> Option<&OsStr> {
    let start = file.components().next();
    if matches!(start, Some(Component::Prefix(_))) && !file.has_root() {
        return Some(file.as_os_str());
    }
    file.file_name()
}

/// Checks a text as the name of a file. What separates folders is a mistake here.
///
/// # Errors
///
/// As [`check`].
pub fn check_text(name: &str) -> Result<(), NameProblem> {
    if name.is_empty() {
        return Err(NameProblem::Missing);
    }
    // It stands for something that could not be shown. As a character of its own,
    // nobody types it.
    if name.contains(char::REPLACEMENT_CHARACTER) {
        return Err(NameProblem::Unreadable);
    }
    let mut found = Vec::new();
    for character in name.chars().filter(|c| FORBIDDEN.contains(c)) {
        if !found.contains(&character) {
            found.push(character);
        }
    }
    let has_control = name.contains(char::is_control);
    if has_control || !found.is_empty() {
        return Err(NameProblem::Characters { found, has_control });
    }
    if name.starts_with(char::is_whitespace) {
        return Err(NameProblem::SpaceAtStart);
    }
    if name.ends_with(char::is_whitespace) {
        return Err(NameProblem::SpaceAtEnd);
    }
    if name.ends_with('.') {
        return Err(NameProblem::DotAtEnd);
    }
    if let Some(device) = device(name) {
        return Err(NameProblem::Reserved(device.to_owned()));
    }
    if name.len() > MAX_NAME {
        return Err(NameProblem::TooLong);
    }
    Ok(())
}

/// The device for which Windows takes a name. It ignores everything from the first
/// dot on, and spaces before that.
fn device(name: &str) -> Option<&str> {
    let start = name.split('.').next()?.trim_end();
    let upper = start.to_ascii_uppercase();
    let is_number = |rest: &str| {
        let mut rest = rest.chars();
        let is_digit = |c: char| c.is_ascii_digit() || RAISED_DIGITS.contains(&c);
        rest.next().is_some_and(is_digit) && rest.next().is_none()
    };
    let is_device = DEVICES.contains(&upper.as_str())
        || NUMBERED_DEVICES
            .iter()
            .any(|device| upper.strip_prefix(device).is_some_and(is_number));
    is_device.then_some(start)
}

/// Makes a name that is possible out of any text and an end that is possible.
/// `None` if nothing of the text is left.
///
/// Only for suggestions: a name that the user has chosen is never changed.
#[must_use]
pub fn fitting(text: &str, end: &str) -> Option<String> {
    let is_wrong = |c: char| is_forbidden(c) || c == char::REPLACEMENT_CHARACTER;
    let pieces = text.split(is_wrong).map(str::trim);
    let pieces: Vec<&str> = pieces.filter(|piece| !piece.is_empty()).collect();
    let text = pieces.join(" ");
    // One byte is left for the sign below.
    let room = MAX_NAME.saturating_sub(end.len() + 1);
    let text = text.get(..text.floor_char_boundary(room))?;
    let text = text.trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    if text.is_empty() {
        return None;
    }
    let sign = device(&format!("{text}{end}")).map_or("", |_| "_");
    Some(format!("{sign}{text}{end}"))
}

/// The name that is suggested for another file with the same database. It is that of
/// `file`, made fitting if it has to be, with `mark` before the extension.
#[must_use]
pub fn suggestion(file: &Path, mark: &str) -> String {
    let name = name_of(file).unwrap_or_default().to_string_lossy();
    if mark.is_empty() && check(file).is_ok() {
        return name.into_owned();
    }
    // What follows the last dot of a name that is wrong need not be an extension.
    let parts = name.rfind('.').filter(|dot| *dot > 0);
    let parts = parts.map(|dot| name.split_at(dot));
    let parts = parts.filter(|(_, end)| check_text(&format!("a{end}")).is_ok());
    let (text, extension) = parts.unwrap_or((&name, EXTENSION));
    let end = format!("{mark}{extension}");
    fitting(text, &end).unwrap_or_else(|| format!("{NAMELESS}{end}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn characters(found: &str, has_control: bool) -> NameProblem {
        NameProblem::Characters {
            found: found.chars().collect(),
            has_control,
        }
    }

    #[test]
    fn names_that_are_possible_everywhere() {
        let longest = format!("{}.kdbx", "a".repeat(250));
        let umlauts = format!("{}.kdbx", "\u{E4}".repeat(125));
        assert_eq!((longest.len(), umlauts.len()), (255, 255));
        for name in [
            "Family.kdbx",
            "Fl\u{FC}ge & S\u{F6}hne (2), \u{201E}privat\u{201C}.kdbx",
            "\u{1F511} Keys \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}.kdbx",
            "\u{65E5}\u{672C}\u{8A9E}.kdbx",
            "2026.12.29 v1.5.kdbx",
            "a..b...c",
            ".kdbx",
            "..a",
            "a .kdbx",
            "no extension",
            "a;b,c=d+e[f]{g}'h'%20#!$@^`~\u{B4}",
            // They only begin like the name of a device.
            "console.kdbx",
            "con-1.kdbx",
            "My con.kdbx",
            "a.con",
            "com.kdbx",
            "com10.kdbx",
            "com\u{2074}.kdbx",
            "comx.kdbx",
            "lpt.kdbx",
            "nul_.kdbx",
            "\u{1F511}com1.kdbx",
            &longest,
            &umlauts,
        ] {
            assert_eq!(check_text(name), Ok(()), "{name:?}");
        }
    }

    #[test]
    fn characters_that_are_not_possible() {
        for character in ['<', '>', ':', '"', '/', '\\', '|', '?', '*'] {
            for name in [
                format!("{character}"),
                format!("{character}a.kdbx"),
                format!("a.kdbx{character}"),
                format!("a{character}b{character}.kdbx"),
            ] {
                let expected = characters(&character.to_string(), false);
                assert_eq!(check_text(&name), Err(expected), "{name:?}");
            }
        }
        assert_eq!(FORBIDDEN.len(), 9);
        // Each one once, and all of them in the order of the name.
        assert_eq!(check_text("a?b:c?d*.kdbx"), Err(characters("?:*", false)));
        for control in ['\0', '\t', '\n', '\r', '\u{1F}', '\u{7F}', '\u{85}'] {
            let name = format!("a{control}b.kdbx");
            assert_eq!(check_text(&name), Err(characters("", true)), "{name:?}");
            let name = format!("a{control}b|.kdbx");
            assert_eq!(check_text(&name), Err(characters("|", true)), "{name:?}");
        }
    }

    #[test]
    fn everything_else_that_is_not_possible() {
        let reserved = |name: &str| NameProblem::Reserved(name.to_owned());
        let too_long = format!("{}.kdbx", "a".repeat(251));
        let umlauts = format!("{}a.kdbx", "\u{E4}".repeat(125));
        assert_eq!((too_long.len(), umlauts.len()), (256, 256));
        for (name, expected) in [
            ("", NameProblem::Missing),
            ("a\u{FFFD}.kdbx", NameProblem::Unreadable),
            (" a.kdbx", NameProblem::SpaceAtStart),
            ("\u{A0}a.kdbx", NameProblem::SpaceAtStart),
            (" ", NameProblem::SpaceAtStart),
            ("a.kdbx ", NameProblem::SpaceAtEnd),
            ("a. ", NameProblem::SpaceAtEnd),
            ("a.", NameProblem::DotAtEnd),
            ("a.kdbx..", NameProblem::DotAtEnd),
            ("...", NameProblem::DotAtEnd),
            ("CON", reserved("CON")),
            ("con.kdbx", reserved("con")),
            ("Con.tar.kdbx", reserved("Con")),
            ("con  .kdbx", reserved("con")),
            ("prn.kdbx", reserved("prn")),
            ("AUX.kdbx", reserved("AUX")),
            ("nul.kdbx", reserved("nul")),
            ("COM0.kdbx", reserved("COM0")),
            ("com9.kdbx", reserved("com9")),
            ("lpt0.kdbx", reserved("lpt0")),
            ("LPT9", reserved("LPT9")),
            ("com\u{B9}.kdbx", reserved("com\u{B9}")),
            ("COM\u{B2}.kdbx", reserved("COM\u{B2}")),
            ("com\u{B3}.kdbx", reserved("com\u{B3}")),
            ("lpt\u{B9}.kdbx", reserved("lpt\u{B9}")),
            ("LPT\u{B2}.kdbx", reserved("LPT\u{B2}")),
            ("lpt\u{B3}", reserved("lpt\u{B3}")),
            (&too_long, NameProblem::TooLong),
            (&umlauts, NameProblem::TooLong),
        ] {
            assert_eq!(check_text(name), Err(expected), "{name:?}");
        }
    }

    #[test]
    fn only_the_name_counts_and_not_the_folders() {
        for folder in ["/a:b/c?", "/con/ x /y.", "/a\\b"] {
            assert_eq!(check(&Path::new(folder).join("Family.kdbx")), Ok(()));
        }
        for folder in ["/", "", "/a/.."] {
            assert_eq!(check(Path::new(folder)), Err(NameProblem::Missing));
        }
        let wrong = characters("?", false);
        assert_eq!(check(Path::new("/a/Fam?ily.kdbx")), Err(wrong));
    }

    /// Windows takes the beginning for a drive and leaves it out of the name.
    #[test]
    fn a_colon_after_the_first_letter_is_a_part_of_the_name() {
        let colon = characters(":", false);
        assert_eq!(check(Path::new("N:w.kdbx")), Err(colon));
        assert_eq!(suggestion(Path::new("N:w.kdbx"), ""), "N w.kdbx");
    }

    #[cfg(windows)]
    #[test]
    fn a_drive_is_no_part_of_the_name() {
        for path in [
            r"C:\Family.kdbx",
            r"C:\a\Family.kdbx",
            r"\\nas\a\Family.kdbx",
        ] {
            assert_eq!(check(Path::new(path)), Ok(()), "{path}");
            assert_eq!(suggestion(Path::new(path), " 2"), "Family 2.kdbx");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_name_can_be_something_else_than_a_text() {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

        let broken = Path::new("/a").join(OsStr::from_bytes(b"F\xE4milie.kdbx"));
        assert_eq!(check(&broken), Err(NameProblem::Unreadable));
        assert_eq!(suggestion(&broken, ""), "F milie.kdbx");
        // It belongs to the name here.
        let one = Path::new("/a/b\\c.kdbx");
        assert_eq!(check(one), Err(characters("\\", false)));
    }

    #[test]
    fn every_problem_has_a_code_and_what_the_text_names() {
        for (problem, code, detail) in [
            (NameProblem::Missing, "file-name-missing", ""),
            (NameProblem::Unreadable, "file-name-unreadable", ""),
            (characters("?:", false), "file-name-characters", "? :"),
            (characters("", true), "file-name-control", ""),
            (
                characters("*", true),
                "file-name-characters-and-control",
                "*",
            ),
            (NameProblem::SpaceAtStart, "file-name-space-at-start", ""),
            (NameProblem::SpaceAtEnd, "file-name-space-at-end", ""),
            (NameProblem::DotAtEnd, "file-name-dot-at-end", ""),
            (
                NameProblem::Reserved("con".into()),
                "file-name-reserved",
                "con",
            ),
            (NameProblem::TooLong, "file-name-too-long", ""),
        ] {
            assert_eq!((problem.code(), &*problem.detail()), (code, detail));
        }
    }

    #[test]
    fn the_extension_is_added_only_where_there_is_none() {
        for (path, expected) in [
            ("/a/Family", "/a/Family.kdbx"),
            ("/a/Family.kdbx", "/a/Family.kdbx"),
            ("/a/Family.old", "/a/Family.old"),
            ("/a.b/con", "/a.b/con.kdbx"),
            // Whoever ends a name in a dot is told so.
            ("/a/Family.", "/a/Family."),
            ("/", "/"),
        ] {
            assert_eq!(with_extension(path.into()), Path::new(expected));
        }
    }

    #[test]
    fn suggestions_out_of_any_text() {
        for (text, expected) in [
            ("Family", "Family.kdbx"),
            ("Family: Fl\u{FC}ge", "Family Fl\u{FC}ge.kdbx"),
            ("a/b\\c", "a b c.kdbx"),
            ("  what?  ", "what.kdbx"),
            ("Family Inc.", "Family Inc.kdbx"),
            ("Family ?.", "Family.kdbx"),
            ("a  b", "a  b.kdbx"),
            ("a\tb\n", "a b.kdbx"),
            ("con", "_con.kdbx"),
            ("LPT\u{B9}.x", "_LPT\u{B9}.x.kdbx"),
            ("con?", "_con.kdbx"),
        ] {
            assert_eq!(fitting(text, EXTENSION).as_deref(), Some(expected));
        }
        for nothing in ["", " ", "?", "...", " . ", "?.:", "\u{FFFD}"] {
            assert_eq!(fitting(nothing, EXTENSION), None, "{nothing:?}");
        }
    }

    #[test]
    fn suggestions_for_another_file() {
        for (file, mark, expected) in [
            // What is right stays as it is.
            ("/a/Family.kdbx", "", "Family.kdbx"),
            ("/a/.Family.KDBX", "", ".Family.KDBX"),
            ("/a/Family", "", "Family"),
            ("/a/Family.kdbx", " 2", "Family 2.kdbx"),
            ("/a/Fam?ily.kdbx", "", "Fam ily.kdbx"),
            ("/a/Family?.kdbx", " 2", "Family 2.kdbx"),
            ("/a/con.kdbx", "", "_con.kdbx"),
            ("/a/Family: 1.5 ?", "", "Family 1.5.kdbx"),
            ("/a/Family.", "", "Family.kdbx"),
            ("/a/?.kdbx", "", "KeeMesh.kdbx"),
            ("/a/?.kdbx", " 2", "KeeMesh 2.kdbx"),
            ("/", "", "KeeMesh.kdbx"),
        ] {
            assert_eq!(suggestion(Path::new(file), mark), expected, "{file}");
        }
    }

    /// Whatever stands in a text: what comes out of it is a name.
    #[test]
    fn every_suggestion_is_possible() {
        let pieces = [
            "a",
            "\u{E4}",
            "\u{1F511}",
            " ",
            ".",
            "?",
            "/",
            "\u{1}",
            "\u{FFFD}",
            "con",
            "COM\u{B9}",
            "\u{3000}",
        ];
        let long = ["a".repeat(260), "\u{E4}".repeat(130), " ".repeat(260)];
        let pieces: Vec<&str> = pieces
            .into_iter()
            .chain(long.iter().map(String::as_str))
            .collect();
        let ends = [EXTENSION, " 2026-12-29 14-05.kdbx", ""];
        let mut made = 0;
        for one in &pieces {
            for two in &pieces {
                for three in &pieces {
                    for end in ends {
                        let text = format!("{one}{two}{three}");
                        if let Some(name) = fitting(&text, end) {
                            assert_eq!(check_text(&name), Ok(()), "{text:?} as {name:?}");
                            assert!(name.ends_with(end));
                            made += 1;
                        }
                        let mark = end.trim_end_matches(EXTENSION);
                        let name = suggestion(&Path::new("/x").join(&text), mark);
                        assert_eq!(check_text(&name), Ok(()), "{text:?} as {name:?}");
                    }
                }
            }
        }
        assert!(made > 5_000, "{made}");
    }
}
