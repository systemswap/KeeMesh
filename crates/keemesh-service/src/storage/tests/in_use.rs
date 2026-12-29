//! Another program has the file open. Windows does not let anybody replace it then.

use std::os::windows::fs::OpenOptionsExt;

use keemesh_platform::files::is_in_use;

use super::*;
use crate::storage::{
    Candidate, NotDeleted,
    shared::{self, NotDone},
};

/// What a program lets the others do while it has a file open.
const NOTHING: u32 = 0;
const READING: u32 = 1;
const READING_AND_WRITING: u32 = 3;

fn open_with(path: &Path, others: u32) -> fs::File {
    let mut options = fs::File::options();
    let options = options.read(true).write(true).share_mode(others);
    options.open(path).unwrap()
}

/// Opens the file at the first try to replace it, and closes it before the next one.
/// `act` is what it does with it.
fn while_it_is_replaced<'a>(
    path: &'a Path,
    act: impl Fn(&fs::File) + 'a,
) -> impl Fn(Step) -> io::Result<()> + 'a {
    let (open, tries) = (Cell::new(None), Cell::new(0));
    move |step| {
        match step {
            Step::Rename if tries.replace(tries.get() + 1) == 0 => {
                let file = open_with(path, READING_AND_WRITING);
                act(&file);
                open.set(Some(file));
            }
            Step::Compare => drop(open.take()),
            _ => {}
        }
        Ok(())
    }
}

#[test]
fn a_save_waits_for_a_program_that_has_the_file_open_for_a_moment() {
    let (folder, path, mut stored) = example();
    let watch = while_it_is_replaced(&path, |_| {});
    assert_eq!(stored.write(b"new", &watch).unwrap(), Written::Replaced);
    assert_eq!(fs::read(&path).unwrap(), b"new");
    assert_eq!(folder.names(), [NAME]);
}

/// Waiting would be of no use if the change was lost afterwards.
#[test]
fn what_such_a_program_has_changed_is_not_replaced() {
    let (folder, path, mut stored) = example();
    let watch = while_it_is_replaced(&path, |mut file| file.write_all(FOREIGN).unwrap());
    let written = stored.write(b"new", &watch).unwrap();
    assert_eq!(written, Written::Beside(folder.path().join(BESIDE)));
    assert_eq!(fs::read(&path).unwrap(), FOREIGN);
    assert_eq!(folder.names(), [BESIDE, NAME]);
}

#[test]
fn a_file_that_nobody_lets_go_of_stays_as_it_is() {
    for others in [READING_AND_WRITING, READING, NOTHING] {
        let (folder, path, mut stored) = example();
        let open = open_with(&path, others);
        let error = stored.write(b"new", &no_watch).unwrap_err();
        assert!(is_in_use(&error), "{others}: {error}");
        let error = replace_any(&path, b"new", &no_watch).unwrap_err();
        assert!(is_in_use(&error), "{others}: {error}");
        drop(open);
        assert_eq!(fs::read(&path).unwrap(), OLD);
        assert_eq!(folder.names(), [NAME]);
        // The next save is like any other one.
        assert_eq!(stored.write(b"new", &no_watch).unwrap(), Written::Replaced);
        assert_eq!(fs::read(&path).unwrap(), b"new");
    }
}

/// Nobody knows then what is in it. "Changed" would put a second file beside it.
#[test]
fn a_file_that_cannot_be_read_now_has_not_changed() {
    let (_folder, path, stored) = example();
    let open = open_with(&path, NOTHING);
    assert!(is_in_use(&stored.look().unwrap_err()));
    assert!(is_in_use(&stored.on_medium(LIMIT).unwrap_err()));
    drop(open);
    assert_eq!(stored.look().unwrap(), FileState::Unchanged);
}

#[test]
fn a_file_that_is_open_is_not_deleted() {
    for others in [READING_AND_WRITING, NOTHING] {
        let (_folder, path, _) = example();
        let file = Candidate::find(&path).unwrap();
        let open = open_with(&path, others);
        let result = file.delete(crate::storage::delete_for_ever);
        assert!(matches!(result, Err(NotDeleted::Failed(_))), "{result:?}");
        drop(open);
        assert_eq!(fs::read(&path).unwrap(), OLD);
        file.delete(crate::storage::delete_for_ever).unwrap();
        assert!(!path.exists());
    }
}

/// At a sync target the caller learns that everything is as before, so that it can
/// try again later.
#[test]
fn nothing_has_happened_at_a_target_that_is_open() {
    let (folder, path, _) = example();
    let new = folder.path().join("new");
    fs::write(&new, "new").unwrap();
    let open = open_with(&path, READING);
    for result in [
        shared::rename(&new, &path, true, &no_watch),
        shared::overwrite(&path, b"new", &no_watch),
        shared::remove(&path, &no_watch),
    ] {
        let Err(NotDone::Unchanged(error)) = result else {
            panic!("{result:?}");
        };
        assert!(is_in_use(&error), "{error}");
    }
    drop(open);
    assert_eq!(fs::read(&path).unwrap(), OLD);
    shared::rename(&new, &path, true, &no_watch).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"new");
}
