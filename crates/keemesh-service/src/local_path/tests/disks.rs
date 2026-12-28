//! A disk that is full, and one that is taken away. Both are real.

use keemesh_sync::target::TargetError;

use super::*;
use crate::storage::tests::disks::{mount, unmount, with_disk};

#[test]
fn a_full_disk_keeps_the_old_file() {
    let name = "local_path::tests::disks::a_full_disk_keeps_the_old_file";
    with_disk(name, |place| {
        mount(place, "2m");
        let example = Example::empty();
        let control = &example.control;
        let path = place.join(NAME);
        fs::write(&path, OLD).unwrap();
        let mut target = example.target_at(&path);
        // More than there is room for.
        let large = vec![7; 3 << 20];
        for place in [Place::Beside("new"), Place::Beside("other")] {
            let result = target.write(place, &large, Condition::IfMissing, control);
            assert_eq!(result, Err(TargetError::Full));
        }
        assert_eq!(fs::read_dir(place).unwrap().count(), 1);
        assert_eq!(fs::read(&path).unwrap(), OLD);
        // What the attempts had taken is free again.
        example
            .send(&mut target, &large[..1 << 20], Existing::Replace)
            .unwrap();
        // This one is damaged after an error, and nobody says anything else.
        let condition = Condition::OverwriteUnseen;
        let result = target.write(Place::Database, &large, condition, control);
        assert_eq!(result, Err(TargetError::Unknown));
        unmount(place);
    });
}

/// The empty folder where the disk was looks like a folder from which somebody
/// has deleted the database.
#[test]
fn a_disk_that_is_not_there_is_no_missing_file() {
    let name = "local_path::tests::disks::a_disk_that_is_not_there_is_no_missing_file";
    with_disk(name, |place| {
        mount(place, "2m");
        let example = Example::empty();
        let control = &example.control;
        let path = place.join(NAME);
        fs::write(&path, OLD).unwrap();
        let mut target = example.target_at(&path);
        target.look(Place::Database, control).unwrap().unwrap();
        let mount_point = target.mount_point().cloned();
        assert_eq!(mount_point, fs::canonicalize(place).ok());
        let destination = Destination {
            mount_point,
            ..example.destination(&path)
        };

        unmount(place);
        // In the same sync, in the next one, and without knowing anything.
        let no_folder = Some(TargetError::NoFolder);
        assert_eq!(target.look(Place::Database, control).err(), no_folder);
        let mut next = example.target_with(destination.clone(), no_watch);
        assert_eq!(next.look(Place::Database, control).err(), no_folder);
        let mut new = example.target_at(&path);
        assert!(new.look(Place::Database, control).unwrap().is_none());

        // Another disk without the file, and the right one again.
        mount(place, "2m");
        assert!(next.look(Place::Database, control).unwrap().is_none());
        fs::write(&path, OLD).unwrap();
        assert!(next.look(Place::Database, control).unwrap().is_some());
        unmount(place);
        // The user has copied the file elsewhere and uses the same way to it.
        fs::write(&path, OLD).unwrap();
        let mut moved = example.target_with(destination, no_watch);
        assert!(moved.look(Place::Database, control).unwrap().is_some());
        assert_ne!(moved.mount_point(), fs::canonicalize(place).ok().as_ref());
    });
}
