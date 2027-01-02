//! Names of files.

use std::{
    ffi::{OsStr, OsString},
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use keemesh_core::model::Uuid;
use keemesh_platform::files::real_path;

/// Longest name of a file in bytes. It is the limit of the usual file
/// systems. Windows counts characters of 16 bits, so a name within this limit is
/// possible there as well.
pub(crate) const MAX_NAME: usize = 255;

/// The end of the name of every new file until it gets its real one. Sync
/// clients leave files with this extension alone.
const TEMPORARY: &str = ".keemesh.tmp";

/// The same for a file that is not encrypted. It is another one, because what is left of
/// a database is kept for the user, and what is left of an attachment is removed.
const PART: &str = ".keemesh-part.tmp";

/// Number of characters that make a temporary name unique.
const RANDOM: usize = 16;

/// The mark in the name of a file that was saved beside another one.
const BESIDE: &str = " (KeeMesh ";

/// How many links may lead from one to the next, as in Linux.
const MAX_LINKS: usize = 40;

/// The file that a name stands for. If the name is a link, this is where it
/// leads, also if there is nothing.
///
/// A name that is no link comes back as it is. Behind a link, the folder gets
/// its real name: "a/../b" would be shown to the user, and would not be
/// recognised as the same file as "b".
pub(crate) fn follow_links(path: &Path) -> io::Result<PathBuf> {
    let end = end_of_links(path)?;
    if end == path {
        return Ok(end);
    }
    let folder = real_path(folder_of(&end));
    Ok(match (folder, end.file_name()) {
        (Ok(folder), Some(name)) => folder.join(name),
        _ => end,
    })
}

fn end_of_links(path: &Path) -> io::Result<PathBuf> {
    let mut current = path.to_owned();
    for _ in 0..MAX_LINKS {
        // Asking a file that is no link for its end is an error with another
        // number on every system, so the kind of the file is asked first.
        match fs::symlink_metadata(&current) {
            Ok(found) if !found.is_symlink() => return Ok(current),
            // Not every system says that this is the reason.
            Err(_) if is_too_long(&current) => {
                return Err(io::ErrorKind::InvalidFilename.into());
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(current),
            Err(error) => return Err(error),
            Ok(_) => {}
        }
        match fs::read_link(&current) {
            // A relative link starts in the folder where it lies.
            Ok(next) => current = folder_of(&current).join(next),
            // Another program has replaced or removed the link in between.
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::InvalidInput | io::ErrorKind::NotFound
                ) =>
            {
                return Ok(current);
            }
            Err(error) => return Err(error),
        }
    }
    Err(io::ErrorKind::InvalidInput.into())
}

/// Whether no file can have this name because it is too long.
fn is_too_long(file: &Path) -> bool {
    let name = file.file_name().unwrap_or_default();
    #[cfg(windows)]
    let length = std::os::windows::ffi::OsStrExt::encode_wide(name).count();
    #[cfg(not(windows))]
    let length = name.len();
    length > MAX_NAME
}

/// The folder in which a file lies.
pub(crate) fn folder_of(file: &Path) -> &Path {
    match file.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder,
        _ => Path::new("."),
    }
}

/// A name for the new file that will take the place of `file`. It is hidden
/// and shows to which file it belongs.
pub(super) fn temporary_name(file: &Path) -> io::Result<OsString> {
    hidden_name(file, TEMPORARY)
}

/// Like [`temporary_name`], for a file that is not encrypted.
pub(super) fn part_name(file: &Path) -> io::Result<OsString> {
    hidden_name(file, PART)
}

fn hidden_name(file: &Path, end: &str) -> io::Result<OsString> {
    let random = Uuid::new_random().map_err(|_| io::ErrorKind::Other)?;
    let mut name = hidden_start(file, end);
    let random = format!("{random:?}");
    name.push(random.get(..RANDOM).unwrap_or(&random));
    name.push(end);
    Ok(name)
}

/// What the hidden names for one file have in common.
fn hidden_start(file: &Path, end: &str) -> OsString {
    let mut start = OsString::from(".");
    let name = file.file_name().unwrap_or_default();
    // Two points and what follows.
    let room = MAX_NAME - 2 - RANDOM - end.len();
    start.push(shortened(name, room));
    start.push(".");
    start
}

/// The name, or its beginning if it is too long. A name that is not UTF-8
/// comes out with replacement characters if it has to be shortened.
fn shortened(name: &OsStr, room: usize) -> OsString {
    if name.len() <= room {
        return name.to_owned();
    }
    let text = name.to_string_lossy();
    text.get(..text.floor_char_boundary(room))
        .unwrap_or_default()
        .into()
}

/// A name for a file beside `file`, for example `Family (KeeMesh 2).kdbx`. It
/// is the same in every language.
pub(super) fn beside_name(file: &Path, number: u32) -> OsString {
    let extension = file.extension().map(|extension| {
        let mut end = OsString::from(".");
        end.push(extension);
        end
    });
    let extension = extension.unwrap_or_default();
    let stem = file.file_stem().unwrap_or_default();
    // Beside "a (KeeMesh 1)" lies "a (KeeMesh 2)".
    let text = stem.to_str();
    let base = text.and_then(|text| {
        let (base, rest) = text.rsplit_once(BESIDE)?;
        let number = rest.strip_suffix(')')?;
        let is_number = !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit());
        is_number.then_some(OsStr::new(base))
    });
    let mark = format!("{BESIDE}{number})");
    let room = MAX_NAME.saturating_sub(mark.len() + extension.len());
    let mut name = shortened(base.unwrap_or(stem), room);
    name.push(mark);
    name.push(extension);
    name
}

/// A name for a damaged `file` that is kept, for example
/// `config.damaged-1.json`.
pub(super) fn damaged_name(file: &Path, number: u32) -> OsString {
    let mut name = file.file_stem().unwrap_or_default().to_owned();
    name.push(format!(".damaged-{number}"));
    if let Some(extension) = file.extension() {
        name.push(".");
        name.push(extension);
    }
    name
}

/// Tries the names that `name` gives for `file` and a number, in the same
/// folder, until `take` has got one that is free.
pub(super) fn free_name(
    file: &Path,
    name: fn(&Path, u32) -> OsString,
    mut take: impl FnMut(&Path) -> io::Result<()>,
) -> io::Result<PathBuf> {
    let folder = folder_of(file);
    for number in 1..=9999 {
        let path = folder.join(name(file, number));
        match take(&path) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            result => return result.map(|()| path),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// A name for a new file in the same folder that nobody has, for example
/// `Family 2.kdbx`. If `file` itself is free, it is that one. It is a
/// suggestion: whoever writes the file looks again.
pub(crate) fn suggest_free(file: &Path) -> PathBuf {
    let is_free = |path: &Path| {
        let found = path.symlink_metadata();
        found.is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
    };
    if is_free(file) {
        return file.to_owned();
    }
    let stem = file.file_stem().unwrap_or_default();
    let mut numbered = (2..=999).map(|number| {
        let mark = format!(" {number}");
        let extension = file.extension().map_or(0, |extension| extension.len() + 1);
        let mut name = shortened(stem, MAX_NAME.saturating_sub(mark.len() + extension));
        name.push(mark);
        if let Some(extension) = file.extension() {
            name.push(".");
            name.push(extension);
        }
        folder_of(file).join(name)
    });
    numbered
        .find(|path| is_free(path))
        .unwrap_or_else(|| file.to_owned())
}

/// A new file that never got its real name, because the program or the
/// computer ended in the middle of a save.
///
/// It can hold changes that the database does not have. Nobody but the user
/// can decide about it, so it is reported and stays where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leftover {
    /// The file. It may be incomplete. If it is not, it is a database like
    /// every other one and can be opened with the same master key.
    pub path: PathBuf,
    /// When it was written.
    pub modified: Option<SystemTime>,
}

/// The files that interrupted saves of `file` have left behind.
///
/// Empty ones hold nothing and are removed, unless they are so young that
/// another program could be about to write them.
pub(crate) fn leftovers(file: &Path) -> Vec<Leftover> {
    /// After this time nobody writes the file any more.
    const DONE: Duration = Duration::from_secs(600);
    let Ok(file) = follow_links(file) else {
        return Vec::new();
    };
    let start = hidden_start(&file, TEMPORARY);
    let Ok(entries) = fs::read_dir(folder_of(&file)) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let metadata = entry.metadata();
        let Some(metadata) = metadata.ok().filter(|metadata| metadata.is_file()) else {
            continue;
        };
        if !is_temporary(&name, &start) {
            continue;
        }
        let modified = metadata.modified().ok();
        let age = modified.and_then(|time| time.elapsed().ok());
        if metadata.len() > 0 {
            let path = entry.path();
            found.push(Leftover { path, modified });
        } else if age.is_some_and(|age| age > DONE) {
            let _ = fs::remove_file(entry.path());
        }
    }
    found.sort_by(|left, right| left.path.cmp(&right.path));
    found
}

fn is_temporary(name: &OsStr, start: &OsStr) -> bool {
    let (name, start) = (name.as_encoded_bytes(), start.as_encoded_bytes());
    let random = name
        .strip_prefix(start)
        .and_then(|rest| rest.strip_suffix(TEMPORARY.as_bytes()));
    random.is_some_and(is_random)
}

fn is_random(part: &[u8]) -> bool {
    part.len() == RANDOM && part.iter().all(u8::is_ascii_hexdigit)
}

/// Whether a name comes from [`part_name`], for whatever file.
pub(super) fn is_part(name: &OsStr) -> bool {
    let name = name.as_encoded_bytes().strip_prefix(b".");
    let name = name.and_then(|name| name.strip_suffix(PART.as_bytes()));
    let parts = name.and_then(|name| name.split_last_chunk::<RANDOM>());
    parts.is_some_and(|(file, random)| is_random(random) && file.len() > 1 && file.ends_with(b"."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use keemesh_platform::testing::TestFolder;

    fn beside(file: &str, number: u32) -> String {
        let name = beside_name(Path::new(file), number);
        name.into_string().unwrap()
    }

    #[test]
    fn names_beside_a_file() {
        assert_eq!(beside("/a/Family.kdbx", 1), "Family (KeeMesh 1).kdbx");
        assert_eq!(beside("Family", 12), "Family (KeeMesh 12)");
        assert_eq!(beside("a.b.kdbx", 1), "a.b (KeeMesh 1).kdbx");
        assert_eq!(
            beside("Family (KeeMesh 1).kdbx", 2),
            "Family (KeeMesh 2).kdbx"
        );
        assert_eq!(
            beside("a (KeeMesh x).kdbx", 1),
            "a (KeeMesh x) (KeeMesh 1).kdbx"
        );
        assert_eq!(
            beside("a (KeeMesh ).kdbx", 1),
            "a (KeeMesh ) (KeeMesh 1).kdbx"
        );
    }

    #[test]
    fn names_for_damaged_files() {
        let name = damaged_name(Path::new("/a/config.json"), 1);
        assert_eq!(name, "config.damaged-1.json");
        assert_eq!(damaged_name(Path::new("config"), 2), "config.damaged-2");
    }

    #[test]
    fn long_names_stay_within_the_limit() {
        for letter in ["a", "\u{E4}", "\u{1F600}"] {
            let long = format!("{}.kdbx", letter.repeat((MAX_NAME - 5) / letter.len()));
            let name = beside(&long, 1234);
            assert!(
                name.len() <= MAX_NAME && name.len() > MAX_NAME - 4,
                "{name}"
            );
            assert!(name.ends_with(" (KeeMesh 1234).kdbx"));
            let name = temporary_name(Path::new(&long)).unwrap();
            assert!(name.len() <= MAX_NAME);
            assert!(is_temporary(
                &name,
                &hidden_start(Path::new(&long), TEMPORARY)
            ));
            // The file system accepts them.
            let folder = TestFolder::new();
            fs::write(folder.path().join(name), "").unwrap();
            fs::write(folder.path().join(beside(&long, 1)), "").unwrap();
        }
    }

    #[test]
    fn a_free_name_is_found() {
        let folder = TestFolder::new();
        let file = folder.path().join("a.kdbx");
        fs::write(folder.path().join("a (KeeMesh 1).kdbx"), "").unwrap();
        let take = |path: &Path| fs::File::create_new(path).map(|_| ());
        let path = free_name(&file, beside_name, take).unwrap();
        assert_eq!(path, folder.path().join("a (KeeMesh 2).kdbx"));
        let fail = |_: &Path| Err(io::ErrorKind::StorageFull.into());
        let error = free_name(&file, beside_name, fail).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::StorageFull);
    }

    #[test]
    fn leftovers_of_the_same_file_are_found() {
        let folder = TestFolder::new();
        let file = folder.path().join("a.kdbx");
        let write = |name: &OsStr, content: &str| {
            let path = folder.path().join(name);
            fs::write(&path, content).unwrap();
            path
        };
        let own = write(&temporary_name(&file).unwrap(), "something");
        let empty = write(&temporary_name(&file).unwrap(), "");
        let old = write(&temporary_name(&file).unwrap(), "");
        let hour = Duration::from_secs(3600);
        let time = SystemTime::now() - hour;
        let handle = fs::File::options().write(true).open(&old).unwrap();
        handle.set_modified(time).unwrap();
        // Windows keeps the name of a deleted file as long as somebody has it open.
        drop(handle);
        for other in [
            temporary_name(Path::new("b.kdbx")).unwrap(),
            temporary_name(Path::new("a.kdbx.kdbx")).unwrap(),
            ".a.kdbx.keemesh.tmp".into(),
            ".a.kdbx.0123456789abcdeg.keemesh.tmp".into(),
            "a.kdbx".into(),
        ] {
            write(&other, "something");
        }
        let found = leftovers(&file);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, own);
        assert!(found[0].modified.is_some());
        assert!(own.exists() && empty.exists());
        assert!(!old.exists());
    }

    #[cfg(unix)]
    #[test]
    fn links_are_followed_to_their_end() {
        use std::os::unix::fs::symlink;
        let folder = TestFolder::new();
        let real = fs::canonicalize(folder.path()).unwrap();
        let path = |name: &str| real.join(name);
        fs::create_dir(path("sub")).unwrap();
        fs::write(path("sub/file"), "").unwrap();
        symlink("sub/file", path("first")).unwrap();
        symlink(path("first"), path("second")).unwrap();
        symlink("sub/missing", path("nowhere")).unwrap();
        symlink("circle", path("circle")).unwrap();
        symlink("../first", path("sub/back")).unwrap();
        symlink("gone/missing", path("no_folder")).unwrap();
        for (name, expected) in [
            ("sub/file", "sub/file"),
            ("missing", "missing"),
            ("second", "sub/file"),
            ("nowhere", "sub/missing"),
            ("sub/back", "sub/file"),
            ("no_folder", "gone/missing"),
        ] {
            assert_eq!(follow_links(&path(name)).unwrap(), path(expected));
        }
        assert!(follow_links(&path("circle")).is_err());
    }
}
