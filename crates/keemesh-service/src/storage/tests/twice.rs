//! The program runs twice, and both save the same file.

use std::collections::BTreeSet;

use super::*;
use crate::storage::{Candidate, delete_for_ever};

/// Whether somebody is about to replace the file.
fn is_claimed(path: &Path) -> bool {
    fs::File::open(path).unwrap().try_lock().is_err()
}

#[test]
fn nobody_gets_between_the_last_look_and_the_new_file() {
    let (_folder, path, mut stored) = example();
    let claimed = RefCell::new(Vec::new());
    let watch = |step| {
        if is_claimed(&path) {
            claimed.borrow_mut().push(step);
        }
        Ok(())
    };
    stored.write(b"new", &watch).unwrap();
    assert_eq!(claimed.take(), [Step::Compare, Step::Rename]);
    assert!(!is_claimed(&path));

    let candidate = Candidate::find(&path).unwrap();
    let delete = |path: &Path, file: &fs::File| {
        assert!(is_claimed(path));
        delete_for_ever(path, file)
    };
    candidate.delete(delete).unwrap();
    assert!(!path.exists());
}

const SAVER: &str = "KEEMESH_TEST_SAVER";
const SAVES: usize = 60;

/// The part of the next test that runs in processes of their own: reads the file,
/// adds a line and saves, as often as it can.
#[test]
fn saver() {
    let Ok(task) = env::var(SAVER) else {
        return;
    };
    let (name, path) = task.split_once(':').unwrap();
    let path = Path::new(path);
    for number in 0..SAVES {
        let (mut content, mut stored) = StoredFile::read(path, LIMIT).unwrap();
        content.extend(format!("{name}{number}\n").bytes());
        stored.write(&content, &no_watch).unwrap();
    }
}

/// Nothing that was reported as saved is missing: each line is in the file or in
/// one beside it.
#[test]
fn two_that_save_at_the_same_time_lose_nothing() {
    let folder = TestFolder::new();
    let path = folder.path().join(NAME);
    fs::write(&path, "").unwrap();
    thread::scope(|scope| {
        for name in ["a", "b"] {
            let task = format!("{name}:{}", path.to_str().unwrap());
            scope.spawn(move || {
                let output = run_alone("storage::tests::twice::saver", SAVER, &task);
                assert!(output.status.success(), "{output:?}");
            });
        }
    });
    let mut found = BTreeSet::new();
    for name in folder.names() {
        let content = fs::read_to_string(folder.path().join(name)).unwrap();
        found.extend(content.lines().map(str::to_owned));
    }
    let saved = ["a", "b"].map(|name| (0..SAVES).map(move |number| format!("{name}{number}")));
    let missing: Vec<_> = saved
        .into_iter()
        .flatten()
        .filter(|line| !found.contains(line))
        .collect();
    assert_eq!(missing, [""; 0]);
}
