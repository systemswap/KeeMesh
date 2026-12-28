//! Disks that are full. They are real.

use keemesh_sync::{status::Problem, target::TargetError};

use super::*;
use crate::{
    Error,
    storage::tests::disks::{mount, unmount, with_disk},
};

/// Fills a disk until there is no room for another database.
fn fill(place: &Path) -> PathBuf {
    let path = place.join("large");
    let mut file = fs::File::create(&path).unwrap();
    let full = std::io::copy(&mut std::io::repeat(1), &mut file);
    assert_eq!(full.unwrap_err().kind(), std::io::ErrorKind::StorageFull);
    path
}

#[test]
fn a_full_target_keeps_its_file() {
    let name = "sync::tests::disks::a_full_target_keeps_its_file";
    with_disk(name, |place| {
        mount(place, "2m");
        let family = Family::new();
        let mut one = family.device("first", &[]);
        let path = place.join("Shared.kdbx");
        one.add_target(&path);
        one.enter("before");
        one.sync_well();
        let old = fs::read(&path).unwrap();
        let large = fill(place);
        one.enter("later");
        let result = one.sync();
        let full = Status::Failed(Problem::Target(TargetError::Full));
        assert_eq!(result.targets[0].state, TargetState::Asked(full));
        assert_eq!(result.follow_up(), FollowUp::Retry);
        assert_eq!(fs::read(&path).unwrap(), old);
        assert_eq!(fs::read_dir(place).unwrap().count(), 2);
        assert_eq!(titles_in(&one.path).len(), 2);
        // The same without a key.
        one.session.lock().unwrap();
        assert_eq!(codes(&one.catch_up()), ["target-full"]);
        assert_eq!(fs::read(&path).unwrap(), old);

        fs::remove_file(large).unwrap();
        one.unlock();
        one.sync_well();
        assert_eq!(titles_in(&path).len(), 2);
        assert_eq!(fs::read_dir(place).unwrap().count(), 1);
        unmount(place);
    });
}

/// What comes from the target is in memory, and nothing says that it is saved.
#[test]
fn a_full_disk_with_the_working_copy_is_told() {
    let name = "sync::tests::disks::a_full_disk_with_the_working_copy_is_told";
    with_disk(name, |place| {
        mount(place, "2m");
        let family = Family::new();
        let mut two = family.device("second", &["one"]);
        two.enter("elsewhere");
        two.sync_well();
        let sent = fs::read(family.target("one")).unwrap();

        let path = place.join("first.kdbx");
        fs::copy(family.working_copy("first"), &path).unwrap();
        let mut one = family.device("other", &[]);
        one.path = path.clone();
        one.session = Session::new(path.clone());
        one.add_target(&family.target("one"));
        one.unlock();
        let old = fs::read(&path).unwrap();
        let large = fill(place);
        let result = one.sync();
        let full = Error::Write(std::io::ErrorKind::StorageFull);
        assert_eq!(result.problem, Some(full));
        assert_eq!(codes(&result), ["working-copy"]);
        assert_eq!(fs::read(&path).unwrap(), old);
        assert_eq!(fs::read(family.target("one")).unwrap(), sent);
        assert_eq!(one.titles(), ["elsewhere"]);
        assert!(!one.session.is_saved());
        assert!(one.session.lock().is_err());

        fs::remove_file(large).unwrap();
        one.sync_well();
        assert!(one.session.is_saved());
        assert_eq!(titles_in(&path), ["elsewhere"]);
        unmount(place);
    });
}
