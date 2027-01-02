//! Somebody else changes the folder while an attachment is written into it. Whatever
//! comes out, no file of anybody else is touched.

use std::os::unix::fs::symlink;

use super::*;
use crate::storage::names::is_part;

const OTHER: &str = "other.txt";

/// A folder with a file that has nothing to do with the export, and perhaps one that is
/// replaced.
fn folder(is_there: bool) -> (TestFolder, PathBuf) {
    let folder = TestFolder::new();
    let inside = folder.path().join("inside");
    fs::create_dir(&inside).unwrap();
    fs::write(inside.join(OTHER), "other").unwrap();
    if is_there {
        fs::write(inside.join(NAME), OLD).unwrap();
    }
    (folder, inside)
}

fn names(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).unwrap();
    let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    let mut names: Vec<_> = names.collect();
    names.sort();
    names
}

/// Runs an export and lets `act` do something before each step once.
fn at_every_step(is_there: bool, act: impl Fn(&Path), check: impl Fn(&Path, io::Result<()>, &str)) {
    let new = new_content();
    for number in 0.. {
        let (_folder, inside) = folder(is_there);
        let was_reached = Cell::new(false);
        let change = || {
            was_reached.set(true);
            act(&inside);
            Ok(())
        };
        let result = export(&inside.join(NAME), &new, &at(number, change));
        if !was_reached.get() {
            assert!(number > 8);
            return;
        }
        assert_eq!(fs::read(inside.join(OTHER)).unwrap(), b"other");
        check(&inside, result, &format!("{is_there}, step {number}"));
    }
}

#[test]
fn a_link_that_appears_leads_to_no_other_file() {
    for is_there in [false, true] {
        let link = |folder: &Path| {
            let _ = fs::remove_file(folder.join(NAME));
            symlink(OTHER, folder.join(NAME)).unwrap();
        };
        at_every_step(is_there, link, |folder, _, case| {
            assert_eq!(names(folder), [NAME, OTHER], "{case}");
        });
    }
}

#[test]
fn another_folder_with_the_same_name_gets_all_or_nothing() {
    for is_there in [false, true] {
        let exchange = |folder: &Path| {
            fs::rename(folder, folder.with_file_name("moved")).unwrap();
            fs::create_dir(folder).unwrap();
            fs::write(folder.join(OTHER), "other").unwrap();
        };
        at_every_step(is_there, exchange, |folder, result, case| {
            let placed = folder.join(NAME);
            if placed.exists() {
                assert!(fs::read(placed).unwrap() == new_content(), "{case}");
            } else if result.is_ok() {
                // It had its name already.
                let moved = folder.with_file_name("moved").join(NAME);
                assert!(fs::read(moved).unwrap() == new_content(), "{case}");
            }
            let moved = folder.with_file_name("moved");
            assert_eq!(fs::read(moved.join(OTHER)).unwrap(), b"other", "{case}");
            for name in names(&moved) {
                // The next export into the folder removes what is left.
                let is_known = [NAME, OTHER].contains(&&*name);
                assert!(is_known || is_part(name.as_ref()), "{case}: {name}");
            }
        });
    }
}

#[test]
fn a_database_that_appears_is_not_replaced() {
    let database = b"\x03\xD9\xA2\x9A\x67\xFB\x4B\xB5 and more";
    for is_there in [false, true] {
        let appears = |folder: &Path| {
            fs::write(folder.join("new"), database).unwrap();
            fs::rename(folder.join("new"), folder.join(NAME)).unwrap();
        };
        at_every_step(is_there, appears, |folder, _, case| {
            let found = fs::read(folder.join(NAME)).unwrap();
            assert!(found == database, "{case}");
        });
    }
}
