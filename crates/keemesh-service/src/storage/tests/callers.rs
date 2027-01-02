//! Every place that writes, renames or deletes a file.
//!
//! What is remembered of a sync target says which working copy has everything
//! that is there. A place that replaced the working copy without a note in its
//! journal would not lose anything at once: only much later an old file could
//! take the place of a newer one. So a new place has to be added here by
//! somebody who has thought about it.

use std::{collections::BTreeMap, fs, path::Path};

/// Calls that change something on a medium: those of the system, and those of
/// `storage` for everybody else.
const CALLS: [&str; 31] = [
    "fs::write(",
    "fs::copy(",
    "fs::rename(",
    "fs::remove_file(",
    "fs::remove_dir(",
    "fs::remove_dir_all(",
    "fs::hard_link(",
    "File::create(",
    "File::create_new(",
    "File::options(",
    "OpenOptions::new(",
    "set_len(",
    "open_to_overwrite(",
    "rename_new(",
    "replace_file(",
    "file.write(",
    "create_new(",
    "create_beside(",
    "replace_any(",
    "export(",
    "move_aside(",
    "delete_for_ever(",
    "file.delete(",
    "write_if_known(",
    "write_or(",
    "place_new(",
    "new.replace(",
    "shared::write_new(",
    "shared::overwrite(",
    "shared::rename(",
    "shared::remove(",
];

/// Every file with such calls, and how many there are.
const KNOWN: [(&str, &[(&str, usize)]); 16] = [
    // The configuration, its backup, and a damaged one.
    (
        "config/store",
        &[("file.write(", 2), ("move_aside(", 2), ("replace_any(", 2)],
    ),
    // They write a new database, a copy and an attachment, and none of them replaces a
    // database.
    ("jobs", &[("create_new(", 2), ("export(", 1)]),
    // The save of the user, which keeps the journal. Two of the calls are those of
    // `Latest` around it.
    ("jobs/save", &[("file.write(", 3), ("write_if_known(", 1)]),
    // The new working copy of a central file. No session has it yet, and an
    // existing file is not replaced.
    ("load", &[("create_new(", 1)]),
    // A target, which is never the working copy (NET-30).
    (
        "local_path/direct",
        &[
            ("shared::overwrite(", 1),
            ("shared::remove(", 1),
            ("shared::rename(", 1),
            ("shared::write_new(", 1),
        ],
    ),
    // The copy in which the database goes on. A session has it only after this,
    // with the notes of the file that was copied.
    // What it deletes is a copy of its own that is of no use.
    ("relocation", &[("create_new(", 1), ("file.delete(", 1)]),
    // A rescued state never replaces a file. What is replaced or deleted is the note
    // beside it.
    (
        "rescue",
        &[
            ("create_beside(", 1),
            ("create_new(", 1),
            ("fs::remove_file(", 1),
            ("replace_any(", 1),
        ],
    ),
    // The user deletes the database.
    ("removal", &[("file.delete(", 1)]),
    (
        "storage/deletion",
        &[("File::options(", 1), ("fs::remove_file(", 1)],
    ),
    // Attachments. What it removes are parts of them that were never complete.
    (
        "storage/export",
        &[("fs::remove_file(", 1), ("place_new(", 2)],
    ),
    // Files that a save has left behind.
    ("storage/names", &[("fs::remove_file(", 1)]),
    (
        "storage/shared",
        &[
            ("File::create_new(", 1),
            ("fs::remove_file(", 2),
            ("open_to_overwrite(", 1),
            ("rename_new(", 1),
            ("replace_file(", 1),
            ("set_len(", 1),
        ],
    ),
    (
        "storage/single",
        &[
            ("fs::remove_file(", 1),
            ("new.replace(", 1),
            ("place_new(", 2),
            ("rename_new(", 1),
        ],
    ),
    // The working copy. All ways lead through `write_or`, which keeps the
    // journal.
    (
        "storage/stored",
        &[("new.replace(", 1), ("place_new(", 2), ("write_or(", 2)],
    ),
    // The files that take the place of others, and get their name above.
    (
        "storage/temporary",
        &[
            ("OpenOptions::new(", 1),
            ("create_new(", 1),
            ("fs::remove_file(", 1),
            ("rename_new(", 1),
            ("replace_file(", 1),
        ],
    ),
    // The working copy during a sync.
    ("sync/side", &[("write_if_known(", 1)]),
];

/// All files with program code of these crates. What is only for tests is left
/// out.
pub(super) fn sources() -> Vec<(String, String)> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut sources = Vec::new();
    for name in ["keemesh-app", "keemesh-service", "keemesh-ui"] {
        let folder = crates.join(name).join("src");
        let mut open = vec![folder.clone()];
        while let Some(path) = open.pop() {
            if path.is_dir() {
                let entries = fs::read_dir(&path).unwrap();
                open.extend(entries.map(|entry| entry.unwrap().path()));
                continue;
            }
            let inside = path.strip_prefix(&folder).unwrap();
            let parts = inside.with_extension("");
            let parts: Vec<_> = parts.iter().map(|part| part.to_str().unwrap()).collect();
            let is_test =
                |part: &&str| *part == "tests" || *part == "testing" || part.ends_with("_tests");
            if parts.iter().any(is_test) || path.extension().is_none_or(|it| it != "rs") {
                continue;
            }
            let text = fs::read_to_string(&path).unwrap();
            let end = text.find("#[cfg(test)]\nmod tests {").unwrap_or(text.len());
            let mut name = format!("{name}/{}", parts.join("/"));
            name = name.trim_start_matches("keemesh-service/").to_owned();
            sources.push((name, text[..end].to_owned()));
        }
    }
    sources
}

/// How often a call is in a text, apart from comments and definitions.
fn count(text: &str, call: &str) -> usize {
    let lines = text
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"));
    let count = |line: &str| {
        let places = line.match_indices(call);
        let is_whole = |(place, _): &(usize, &str)| {
            let before = &line[..*place];
            let is_part = |last: char| last.is_alphanumeric() || last == '_' || last == ':';
            !before.ends_with(is_part) && !before.ends_with("fn ") || before.ends_with("std::")
        };
        places.filter(is_whole).count()
    };
    lines.map(count).sum()
}

#[test]
fn every_place_that_writes_is_known() {
    let mut found = BTreeMap::new();
    let sources = sources();
    assert!(sources.len() > 40);
    for (name, text) in &sources {
        let counts = CALLS.iter().map(|call| (*call, count(text, call)));
        let counts: BTreeMap<_, _> = counts.filter(|(_, count)| *count > 0).collect();
        if !counts.is_empty() {
            found.insert(name.as_str(), counts);
        }
    }
    let known = KNOWN.map(|(name, calls)| (name, calls.iter().copied().collect()));
    assert_eq!(found, BTreeMap::from(known), "{found:#?}");
}

#[test]
fn the_test_sees_what_it_looks_for() {
    let text = "// fs::write(a)\nfs::write(b); std::fs::write(c);\nfn export(d) {}\n\
                my_export(e); storage.write_if_known(f)";
    let counts = ["fs::write(", "export(", "write_if_known("].map(|call| count(text, call));
    assert_eq!(counts, [2, 0, 1]);
}
