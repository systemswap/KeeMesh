//! An attachment is not encrypted. Nothing of it stays in the folder when the program
//! ends before the file is complete.

use keemesh_platform::files::NamelessFile;

use super::*;
use crate::storage::{
    export::create_plain,
    names::{is_part, part_name, temporary_name},
};

/// The program ends at every step of an export, in another process. `check` gets the
/// number of the step and the names that are in the folder afterwards.
fn end_at_every_step(old: Option<&[u8]>, mut check: impl FnMut(usize, &TestFolder, &Path)) {
    let steps = old.map_or_else(|| count_steps(export), |_| STEPS.len() - 1);
    for number in 0..=steps {
        let folder = TestFolder::new();
        let path = folder.path().join(NAME);
        if let Some(old) = old {
            fs::write(&path, old).unwrap();
        }
        let task = format!("export:{number}:{}", path.to_str().unwrap());
        let output = run_alone("storage::tests::crash", CRASH, &task);
        let expected = if number == steps { 0 } else { CRASHED };
        assert_eq!(output.status.code(), Some(expected), "step {number}");
        check(number, &folder, &path);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_program_that_ends_at_any_step_leaves_nothing_of_a_new_file() {
    let folder = TestFolder::new();
    if NamelessFile::create(folder.path()).is_none() {
        keemesh_platform::testing::skip("a file without a name", "not in this file system");
        return;
    }
    let new = new_content();
    // The last two force the file and its name to the medium.
    let placed = count_steps(export) - 2;
    end_at_every_step(None, |number, folder, path| {
        if number < placed {
            assert!(folder.names().is_empty(), "step {number}");
        } else {
            assert_eq!(folder.names(), [NAME]);
            assert!(fs::read(path).unwrap() == new);
        }
    });
}

fn make_old(path: &Path, age: Duration) {
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(SystemTime::now() - age).unwrap();
}

const TWO_HOURS: Duration = Duration::from_secs(7200);

/// A file that takes the place of another one needs a name. What is left of it is not
/// taken for a part of a database, and the next export into the folder removes it.
#[test]
fn the_next_export_removes_what_an_interrupted_one_has_left() {
    let mut count = 0;
    end_at_every_step(Some(OLD), |number, folder, path| {
        let mut parts = folder.names();
        parts.retain(|name| is_part(name.as_ref()));
        let is_written = (1..STEPS.len() - 2).contains(&number);
        assert_eq!(parts.len(), usize::from(is_written), "step {number}");
        let Some(part) = parts.pop().map(|name| folder.path().join(name)) else {
            return;
        };
        count += 1;
        assert!(leftovers(path).is_empty());
        // Perhaps another program is still writing it.
        export(&folder.path().join("other.txt"), b"other", &no_watch).unwrap();
        assert!(part.exists());
        make_old(&part, TWO_HOURS);
        export(&folder.path().join("third.txt"), b"third", &no_watch).unwrap();
        assert!(!part.exists());
        assert_eq!(folder.names(), [NAME, "other.txt", "third.txt"]);
        assert!(fs::read(path).unwrap() == OLD);
    });
    assert!(count > 5);
}

#[test]
fn only_old_parts_of_exports_are_removed() {
    let folder = TestFolder::new();
    let path = folder.path().join("photo.jpg");
    let name = |name: io::Result<std::ffi::OsString>| name.unwrap().into_string().unwrap();
    let mut kept = vec![
        // What is left of a database can have changes that are nowhere else.
        name(temporary_name(&path)),
        "photo.jpg.0123456789abcdef.keemesh-part.tmp".to_owned(),
        "..0123456789abcdef.keemesh-part.tmp".to_owned(),
        ".0123456789abcdef.keemesh-part.tmp".to_owned(),
        ".photo.jpg.0123456789abcdeg.keemesh-part.tmp".to_owned(),
        ".photo.jpg0123456789abcdef.keemesh-part.tmp".to_owned(),
        ".photo.jpg.0123456789abcdef.keemesh-part.tmp.jpg".to_owned(),
        ".photo.jpg.keemesh-part.tmp".to_owned(),
    ];
    for name in &kept {
        fs::write(folder.path().join(name), "something").unwrap();
        make_old(&folder.path().join(name), TWO_HOURS);
    }
    let long = PathBuf::from("\u{E4}".repeat(126));
    for (file, age, stays) in [
        (&*path, TWO_HOURS, false),
        (Path::new("b.txt"), Duration::from_secs(3700), false),
        (&*long, TWO_HOURS, false),
        (&*path, Duration::from_secs(3000), true),
    ] {
        let name = name(part_name(file));
        assert!(name.len() <= crate::storage::MAX_NAME);
        fs::write(folder.path().join(&name), "something").unwrap();
        make_old(&folder.path().join(&name), age);
        if stays {
            kept.push(name);
        }
    }
    // A folder is none, whatever its name is.
    let inside = name(part_name(&path));
    fs::create_dir(folder.path().join(&inside)).unwrap();
    kept.push(inside);
    #[cfg(unix)]
    {
        // Nor is a link, even if it leads to an old file.
        let link = name(part_name(&path));
        let old = folder.path().join("old.txt");
        fs::write(&old, "old").unwrap();
        make_old(&old, TWO_HOURS);
        std::os::unix::fs::symlink("old.txt", folder.path().join(&link)).unwrap();
        kept.extend([link, "old.txt".to_owned()]);
    }
    export(&path, b"new", &no_watch).unwrap();
    kept.push("photo.jpg".to_owned());
    kept.sort();
    assert_eq!(folder.names(), kept);
}

/// The system has no files without a name, or not in this folder.
#[test]
fn a_new_file_is_written_without_that_help_as_well() {
    let new = new_content();
    for number in 0..STEPS.len() - 1 {
        let folder = TestFolder::new();
        let path = folder.path().join(NAME);
        let fail = || Err(io::ErrorKind::StorageFull.into());
        create_plain(None, &path, &new, &at(number, fail)).unwrap_err();
        assert!(folder.names().is_empty(), "step {number}");
        create_plain(None, &path, &new, &no_watch).unwrap();
        assert_eq!(folder.names(), [NAME]);
        assert!(fs::read(&path).unwrap() == new);
        // A file that has appeared in the meantime stays.
        for nameless in [None, NamelessFile::create(folder.path())] {
            let error = create_plain(nameless, &path, b"newer", &no_watch).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
            assert!(fs::read(&path).unwrap() == new);
            assert_eq!(folder.names(), [NAME]);
        }
    }
}
