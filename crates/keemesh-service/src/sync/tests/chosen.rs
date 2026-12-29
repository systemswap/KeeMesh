//! Places that the user chooses for a target.

use super::*;
use crate::{Error, Result, testing::OLD_FORMAT};

/// Looks at a place for a device.
fn look(device: &Device, path: &Path, expected: Expected) -> Result<CheckedPlace> {
    let job = PlaceJob {
        path: path.to_owned(),
        expected,
        working_copy: device.path.clone(),
    };
    job.run()
}

fn choose(device: &mut Device, path: &Path, expected: Expected) {
    let checked = look(device, path, expected).unwrap();
    device
        .config
        .add_checked_target(&device.path, checked)
        .unwrap();
}

fn code(result: Result<CheckedPlace>) -> &'static str {
    result.map_or_else(|error| error.code(), |_| "")
}

/// The next start of the program knows what this one knew.
pub(super) fn restart(device: &mut Device, family: &Family) {
    let folder = family.folder.path();
    let paths = keemesh_platform::AppPaths {
        config: folder.join("config"),
        data: folder.join("data"),
        documents: None,
    };
    device.config.register(crate::config::Registered {
        name: "Example".to_owned(),
        path: device.path.clone(),
        key_file: None,
    });
    let (mut store, _, _) = crate::config::ConfigStore::open(&paths);
    store.save_job(&device.config).run().unwrap();
    let (_, config, _) = crate::config::ConfigStore::open(&paths);
    device.config = config;
}

#[test]
fn a_new_file_is_created_and_an_existing_one_is_merged() {
    let family = Family::new();
    let shared = family.target("one");
    let mut one = family.device("first", &[]);
    choose(&mut one, &shared, Expected::Nothing);
    assert!(!shared.exists());
    one.enter("from one");
    one.sync_well();
    assert_eq!(sorted_titles_in(&shared), ["from one"]);

    let mut two = family.device("second", &[]);
    two.enter("from two");
    choose(&mut two, &shared, Expected::Database);
    two.sync_well();
    assert_eq!(two.titles(), ["from one", "from two"]);
    assert_eq!(sorted_titles_in(&shared), ["from one", "from two"]);
}

/// The drive is taken away or somebody deletes the file before the first sync
/// has read it: a second one beside the real one would divide the devices.
#[test]
fn a_chosen_file_that_is_gone_before_the_first_sync_is_not_created() {
    let family = Family::new();
    let shared = family.target("one");
    let mut one = family.device("first", &[]);
    fs::copy(&one.path, &shared).unwrap();
    choose(&mut one, &shared, Expected::Database);
    fs::remove_file(&shared).unwrap();
    one.enter("here");
    restart(&mut one, &family);
    for _ in 0..2 {
        let result = one.sync();
        assert_eq!(codes(&result), ["target-missing"]);
        assert_eq!(result.follow_up(), FollowUp::User);
        assert!(!shared.exists());
    }
    one.agreed.create_again = true;
    one.sync_well();
    assert_eq!(titles_in(&shared), ["here"]);
}

/// Only the folder where a drive is mounted otherwise is there. The place was
/// seen on another file system, so nothing is created here.
#[test]
fn a_place_on_a_drive_that_is_not_connected_is_not_used() {
    let family = Family::new();
    let shared = family.target("one");
    let mut one = family.device("first", &[]);
    let mut checked = look(&one, &shared, Expected::Nothing).unwrap();
    assert!(checked.mount_point.is_some());
    checked.mount_point = Some("/another/file/system".into());
    one.config.add_checked_target(&one.path, checked).unwrap();
    let result = one.sync();
    assert_ne!(codes(&result), ["synced"]);
    assert!(!shared.exists());
}

#[test]
fn what_cannot_be_a_target_is_refused_at_once() {
    let family = Family::new();
    let one = family.device("first", &[]);
    let folder = family.folder.path();
    let text = folder.join("text.kdbx");
    fs::write(&text, "no database").unwrap();
    let old = folder.join("old.kdbx");
    fs::write(&old, OLD_FORMAT).unwrap();
    let (database, nothing) = (Expected::Database, Expected::Nothing);
    for (path, expected, refused) in [
        (one.path.clone(), database, "target-is-working-copy"),
        (one.path.clone(), nothing, "target-is-working-copy"),
        (text.clone(), database, "not-kdbx"),
        (text, nothing, "write-exists"),
        (family.target("one"), database, "read-not-found"),
        (family.target("one"), nothing, ""),
        (folder.join("no/folder.kdbx"), nothing, "write-not-found"),
        (folder.join("one"), database, "read-no-file"),
        // Whether it may be converted is a question of the sync.
        (old, database, ""),
    ] {
        assert_eq!(
            code(look(&one, &path, expected)),
            refused,
            "{path:?} {expected:?}"
        );
    }
}

/// A link is the file to which it leads, and takes its name also if it leads nowhere.
/// Windows lets only an administrator make one.
#[cfg(unix)]
#[test]
fn a_link_cannot_be_a_target_either() {
    use std::os::unix::fs::symlink;

    let family = Family::new();
    let one = family.device("first", &[]);
    let folder = family.folder.path();
    let (link, nowhere) = (folder.join("link.kdbx"), folder.join("nowhere.kdbx"));
    symlink(&one.path, &link).unwrap();
    symlink(folder.join("gone"), &nowhere).unwrap();
    for (path, expected, refused) in [
        (&link, Expected::Database, "target-is-working-copy"),
        (&link, Expected::Nothing, "target-is-working-copy"),
        (&nowhere, Expected::Nothing, "write-exists"),
    ] {
        assert_eq!(code(look(&one, path, expected)), refused, "{expected:?}");
    }
}

/// Its thread has ended without an answer.
#[test]
fn a_sync_that_is_lost_does_not_block_the_next_one() {
    let family = Family::new();
    let mut one = family.device("first", &["one"]);
    let request = one.request();
    drop(one.session.sync_job(request).unwrap().unwrap());
    let request = one.request();
    assert!(one.session.sync_job(request).unwrap().is_none());
    one.session.sync_lost();
    assert!(!one.session.is_syncing());
    one.sync_well();
}

#[test]
fn the_error_about_the_working_copy_has_a_name_of_its_own() {
    assert_eq!(Error::IsWorkingCopy.code(), "target-is-working-copy");
}
