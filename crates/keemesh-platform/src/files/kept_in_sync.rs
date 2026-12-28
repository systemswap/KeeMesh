//! Whether other programs take a file to other devices.

use std::{ffi::OsStr, fs, path::Path};

/// Files and folders that a sync program puts into the topmost folder that it
/// keeps in sync.
const MARKS: [&str; 6] = [
    ".SynologyWorkingDirectory",
    ".stfolder",
    ".dropbox",
    ".dropbox.cache",
    ".nextcloudsync.log",
    ".owncloudsync.log",
];

/// The beginnings and the end of the name of such a file whose middle is another
/// one in every folder.
const LISTS: ([&str; 2], &str) = ([".sync_", "._sync_"], ".db");

/// Whether a file lies in a folder that a known sync program keeps in sync.
///
/// Not every program leaves a mark in its folder, and a mark can be left over. So
/// this is good for a suggestion and never for a decision without the user.
#[must_use]
pub fn is_kept_in_sync(file: &Path) -> bool {
    // What a link leads to is what other devices see.
    let file = file.canonicalize().unwrap_or_else(|_| file.to_owned());
    file.ancestors().skip(1).any(has_mark)
}

fn has_mark(folder: &Path) -> bool {
    if MARKS.iter().any(|mark| folder.join(mark).exists()) {
        return true;
    }
    let Ok(entries) = fs::read_dir(folder) else {
        return false;
    };
    let mut names = entries.flatten().map(|entry| entry.file_name());
    names.any(|name| is_list(&name))
}

fn is_list(name: &OsStr) -> bool {
    let (beginnings, end) = LISTS;
    name.to_str().is_some_and(|name| {
        name.ends_with(end)
            && beginnings
                .iter()
                .any(|beginning| name.starts_with(beginning))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestFolder;

    #[test]
    fn a_mark_counts_for_everything_below_it() {
        for mark in [".stfolder", ".sync_0123abcd.db", "._sync_0123abcd.db"] {
            let folder = TestFolder::new();
            let below = folder.path().join("synced").join("deep");
            fs::create_dir_all(&below).unwrap();
            let (inside, outside) = (below.join("a.kdbx"), folder.path().join("a.kdbx"));
            assert!(!is_kept_in_sync(&inside));
            fs::write(folder.path().join("synced").join(mark), b"").unwrap();
            assert!(is_kept_in_sync(&inside), "{mark}");
            assert!(!is_kept_in_sync(&outside), "{mark}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_link_counts_like_its_file() {
        let folder = TestFolder::new();
        let synced = folder.path().join("synced");
        fs::create_dir(&synced).unwrap();
        fs::write(synced.join(".stfolder"), b"").unwrap();
        fs::write(synced.join("a.kdbx"), b"").unwrap();
        let link = folder.path().join("link.kdbx");
        std::os::unix::fs::symlink(synced.join("a.kdbx"), &link).unwrap();
        assert!(is_kept_in_sync(&link));
    }

    #[test]
    fn a_similar_name_is_no_mark() {
        for name in ["sync_1.db", ".sync_1.txt", "a.sync_1.db"] {
            assert!(!is_list(OsStr::new(name)), "{name}");
        }
    }
}
