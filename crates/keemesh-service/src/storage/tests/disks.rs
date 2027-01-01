//! A disk that is full, one that is taken away, and one that can only be read all of
//! a sudden.
//!
//! They are real: the tests run themselves again in a namespace of their own,
//! where a user without rights may mount a file system in memory.

use std::{cell::Cell, env, fs, io, path::Path, process::Command};

use keemesh_platform::testing::{TestFolder, skip};

use super::{NAME, OLD, STEPS, at, new_content, read};
use crate::storage::{FileState, Written, create_beside, create_new, no_watch, replace_any};

/// Names the empty folder in which a test may mount something.
const PLACE: &str = "KEEMESH_TEST_DISK";

/// Runs `test` in this process if it has a place for a disk. Otherwise starts
/// a process that has one, for the test with this full name.
pub(crate) fn with_disk(name: &str, test: impl FnOnce(&Path)) {
    if let Some(place) = env::var_os(PLACE) {
        return test(Path::new(&place));
    }
    if !cfg!(target_os = "linux") {
        return;
    }
    let unshare = || {
        let mut command = Command::new("unshare");
        command.args(["--user", "--map-root-user", "--mount"]);
        command
    };
    let is_possible = unshare().arg("true").output();
    if !is_possible.is_ok_and(|output| output.status.success()) {
        return skip(
            "unshare",
            "a user without rights cannot mount anything here",
        );
    }
    let folder = TestFolder::new();
    let output = unshare()
        .arg(env::current_exe().unwrap())
        .args(["--exact", name])
        .env(PLACE, folder.path())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && text.contains("1 passed"),
        "{text}"
    );
}

pub(crate) fn mount(place: &Path, size: &str) {
    let options = format!("size={size},mode=700");
    let mut command = Command::new("mount");
    command.args(["-t", "tmpfs", "-o", &options, "none"]);
    assert!(command.arg(place).status().unwrap().success());
}

pub(crate) fn unmount(place: &Path) {
    assert!(
        Command::new("umount")
            .arg(place)
            .status()
            .unwrap()
            .success()
    );
}

#[test]
fn a_full_disk_leaves_the_old_file() {
    let name = "storage::tests::disks::a_full_disk_leaves_the_old_file";
    with_disk(name, |place| {
        mount(place, "2m");
        let path = place.join(NAME);
        fs::write(&path, OLD).unwrap();
        let mut stored = read(&path);
        // More than there is room for.
        let new = new_content();
        let full = io::ErrorKind::StorageFull;
        assert_eq!(stored.write(&new, &no_watch).unwrap_err().kind(), full);
        assert_eq!(
            replace_any(&path, &new, &no_watch).unwrap_err().kind(),
            full
        );
        let other = place.join("new.kdbx");
        assert_eq!(
            create_new(&other, &new, &no_watch).unwrap_err().kind(),
            full
        );
        assert_eq!(
            create_beside(&path, &new, &no_watch).unwrap_err().kind(),
            full
        );
        assert_eq!(fs::read(&path).unwrap(), OLD);
        assert_eq!(fs::read_dir(place).unwrap().count(), 1);

        // Everything that the attempts had taken is free again.
        let half = &new[..new.len() / 2];
        assert_eq!(stored.write(half, &no_watch).unwrap(), Written::Replaced);
        assert!(fs::read(&path).unwrap() == half);
        // Now there is no room for a second version beside the first one.
        assert_eq!(stored.write(half, &no_watch).unwrap_err().kind(), full);
        assert!(fs::read(&path).unwrap() == half);
        assert_eq!(fs::read_dir(place).unwrap().count(), 1);
        unmount(place);
    });
}

#[test]
fn a_disk_that_was_taken_away_is_missed() {
    let name = "storage::tests::disks::a_disk_that_was_taken_away_is_missed";
    with_disk(name, |place| {
        mount(place, "2m");
        let path = place.join(NAME);
        fs::write(&path, OLD).unwrap();
        let mut stored = read(&path);
        unmount(place);
        // The folder is still there, but it is another one.
        let missing = io::ErrorKind::NotFound;
        assert_eq!(stored.look().unwrap_err().kind(), missing);
        assert_eq!(stored.write(b"new", &no_watch).unwrap_err().kind(), missing);
        assert_eq!(fs::read_dir(place).unwrap().count(), 0);
        // A disk that comes back is recognised by its file.
        mount(place, "2m");
        fs::write(&path, OLD).unwrap();
        assert_eq!(stored.look().unwrap(), FileState::Unchanged);
        assert_eq!(stored.write(b"new", &no_watch).unwrap(), Written::Replaced);
        unmount(place);
    });
}

/// Lets something happen to the disk before each step of a save, and looks at what is
/// there afterwards, in the folder and on the disk.
fn with_trouble_at_any_step(place: &Path, trouble: fn(&Path) -> bool, repair: fn(&Path)) {
    let mut reached = 0;
    for wanted in 0..STEPS.len() {
        // What lies below the disk is another folder, which stays empty.
        let disk = place.join("disk");
        let _ = fs::create_dir(&disk);
        mount(&disk, "9m");
        let second = place.join("second");
        let _ = fs::create_dir(&second);
        let mut bind = Command::new("mount");
        bind.arg("--bind").args([&disk, &second]);
        assert!(bind.status().unwrap().success());

        let path = disk.join(NAME);
        fs::write(&path, OLD).unwrap();
        let mut stored = read(&path);
        let new = new_content();
        let is_hit = Cell::new(false);
        let result = stored.write(
            &new,
            &at(wanted, || {
                is_hit.set(trouble(&disk));
                Ok(())
            }),
        );
        if is_hit.get() {
            reached += 1;
            // The second name shows the disk whatever has happened to the first one.
            let content = fs::read(second.join(NAME)).unwrap();
            let is_there = content == new;
            assert!(is_there || content == OLD, "step {wanted}");
            assert!(is_there || result.is_err(), "step {wanted}: {result:?}");
            repair(&disk);
        }
        unmount(&second);
        unmount(&disk);
        // Nothing was written where the disk is missing.
        assert_eq!(fs::read_dir(&disk).unwrap().count(), 0, "step {wanted}");
    }
    assert!(reached > 6, "{reached}");
}

#[test]
fn a_disk_that_is_pulled_out_at_any_step_has_a_complete_file() {
    let name = "storage::tests::disks::a_disk_that_is_pulled_out_at_any_step_has_a_complete_file";
    with_disk(name, |place| {
        let pull = |disk: &Path| {
            let pulled = Command::new("umount").arg("--lazy").arg(disk).status();
            pulled.unwrap().success()
        };
        // Something has to be there that can be unmounted.
        with_trouble_at_any_step(place, pull, |disk| mount(disk, "1m"));
    });
}

/// A file system does that with itself when it finds an error.
#[test]
fn a_disk_that_can_only_be_read_from_any_step_on_has_a_complete_file() {
    let name =
        "storage::tests::disks::a_disk_that_can_only_be_read_from_any_step_on_has_a_complete_file";
    with_disk(name, |place| {
        let protect = |disk: &Path| {
            let mut command = Command::new("mount");
            command.args(["-o", "remount,bind,ro"]).arg(disk);
            // It is not possible while a file is open for writing.
            command.output().unwrap().status.success()
        };
        with_trouble_at_any_step(place, protect, |_| ());
    });
}
