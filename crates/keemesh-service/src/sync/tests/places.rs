//! Targets at which something is wrong. The working copy and every other target
//! are as good as without them.

use keemesh_sync::{status::Problem, target::TargetError};

use super::*;

fn failed(error: TargetError) -> TargetState {
    TargetState::Asked(Status::Failed(Problem::Target(error)))
}

/// Syncs a change of the device with target "one", at which something is wrong,
/// and with "two", which has to get it.
fn sync_with_the_other(device: &mut Device, family: &Family, title: &str) -> TargetResult {
    device.enter(title);
    let mut result = device.sync();
    assert_eq!(result.problem, None);
    assert_eq!(result.targets[1].state.code(), "synced");
    let expected = device.titles();
    assert!(expected.contains(&title.to_owned()));
    assert_eq!(sorted_titles_in(&device.path), expected);
    assert_eq!(sorted_titles_in(&family.target("two")), expected);
    result.targets.swap_remove(0)
}

/// Nobody creates it: the folder where a disk or a share is mounted looks like
/// this if it is not there.
#[test]
fn a_folder_that_is_gone_is_not_created() {
    let family = Family::new();
    let mut one = family.device("first", &["one", "two"]);
    let folder = family.folder.path().join("one");
    let away = family.folder.path().join("away");
    for (number, title) in ["never there", "gone"].into_iter().enumerate() {
        fs::rename(&folder, &away).unwrap();
        let target = sync_with_the_other(&mut one, &family, title);
        assert_eq!(target.state, failed(TargetError::NoFolder));
        assert_eq!(target.state.follow_up(), FollowUp::Retry);
        assert!(!folder.exists());
        // It is back, and everything arrives.
        fs::rename(&away, &folder).unwrap();
        one.sync_well();
        assert_eq!(titles_in(&family.target("one")).len(), number + 1);
    }
}

#[test]
fn a_folder_instead_of_the_file_stays() {
    let family = Family::new();
    let mut one = family.device("first", &["one", "two"]);
    let path = family.target("one");
    fs::create_dir(&path).unwrap();
    fs::write(path.join("something"), "").unwrap();
    let target = sync_with_the_other(&mut one, &family, "here");
    assert_eq!(target.state, failed(TargetError::Refused));
    assert!(path.join("something").exists());
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
}

/// What an interrupted upload leaves behind. It may also be the first moment of
/// a file that is coming, so the user decides.
#[test]
fn an_empty_or_broken_file_is_replaced_only_with_consent() {
    for content in [&b""[..], b"no database", OLD_AND_CUT] {
        let family = Family::new();
        let mut one = family.device("first", &["one", "two"]);
        let path = family.target("one");
        fs::write(&path, content).unwrap();
        let target = sync_with_the_other(&mut one, &family, "here");
        let code = target.state.code();
        assert_eq!(code, "target-unreadable");
        assert_eq!(target.state.follow_up(), FollowUp::User);
        assert_eq!(fs::read(&path).unwrap(), content);
        // The first question stays when the database is locked.
        one.enter("later");
        one.session.lock().unwrap();
        assert_eq!(codes(&one.catch_up())[0], "locked");
        assert_eq!(fs::read(&path).unwrap(), content);
        one.unlock();
        one.agreed.replace_unreadable = true;
        one.sync_well();
        assert_eq!(titles_in(&path).len(), 2);
        // Somebody may still get something out of the old one.
        let files = fs::read_dir(path.parent().unwrap()).unwrap();
        let files = files.map(|file| fs::read(file.unwrap().path()).unwrap());
        let files: Vec<_> = files.collect();
        assert_eq!(files.len(), 2);
        assert!(files.iter().any(|file| file == content));
    }
}

/// The start of a database.
const OLD_AND_CUT: &[u8] = crate::testing::OLD_FORMAT.split_at(200).0;

#[test]
fn every_name_works() {
    let family = Family::new();
    let mut one = family.device("first", &[]);
    let long = format!("{}.kdbx", "\u{E4}".repeat(125));
    #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
    let mut paths: Vec<PathBuf> = [&*long, "F\u{E4}milie.kdbx", "Fa\u{308}milie.kdbx", "-r"]
        .iter()
        .map(|name| family.folder.path().join("one").join(name))
        .collect();
    #[cfg(target_os = "linux")]
    {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt as _};
        let name = OsStr::from_bytes(b"F\xE4milie.kdbx");
        paths.push(family.folder.path().join("one").join(name));
    }
    for path in &paths {
        one.add_target(path);
    }
    for title in ["first", "second"] {
        one.enter(title);
        let result = one.sync_well();
        assert!(result.targets.iter().all(|target| target.has_written));
        let expected = one.titles();
        for path in &paths {
            assert_eq!(sorted_titles_in(path), expected);
        }
    }
    let count = fs::read_dir(family.folder.path().join("one")).unwrap();
    assert_eq!(count.count(), paths.len());
}

#[test]
fn a_name_that_no_file_can_have_is_refused() {
    let family = Family::new();
    let mut one = family.device("first", &[]);
    let path = family.folder.path().join("one").join("a".repeat(300));
    one.add_target(&path);
    one.add_target(&family.target("two"));
    let target = sync_with_the_other(&mut one, &family, "here");
    assert_eq!(target.state, failed(TargetError::Refused));
}

/// The changes would never leave the computer (NET-30).
#[test]
fn the_working_copy_is_no_target() {
    let family = Family::new();
    let mut one = family.device("first", &[]);
    let detour = family.folder.path().join("one/../first.kdbx");
    one.add_target(&detour);
    one.add_target(&family.target("two"));
    let target = sync_with_the_other(&mut one, &family, "here");
    assert_eq!(target.state, TargetState::IsWorkingCopy);
    assert_eq!(target.state.code(), "target-is-working-copy");
    assert_eq!(target.state.follow_up(), FollowUp::User);
    assert_eq!(one.statuses(), ["target-is-working-copy", "synced"]);
}

/// The working copy lies in the folder of another program that syncs files, and
/// the target is beside it.
#[test]
fn a_target_beside_the_working_copy_works() {
    let family = Family::new();
    let mut one = family.device("first", &[]);
    let beside = family.folder.path().join("beside.kdbx");
    one.add_target(&beside);
    one.enter("here");
    one.sync_well();
    assert_eq!(titles_in(&beside), ["here"]);
}

/// The file at the target is the one of another device. Its salt is another one,
/// and this device takes over only what belongs into its own working copy.
#[test]
fn a_target_that_is_overwritten_directly_works() {
    let family = Family::new();
    let mut one = family.device("first", &[]);
    let path = family.target("one");
    let id = one.add_target(&path);
    let set = |target: &mut crate::config::Target| target.overwrites_directly = true;
    one.config.change_target(&one.path, id, set);
    let mut two = family.device("second", &["one"]);
    for number in 0..3 {
        one.enter(&format!("one {number}"));
        one.sync_well();
        two.enter(&format!("two {number}"));
        two.sync_well();
    }
    one.sync_well();
    assert_eq!(one.titles().len(), 6);
    assert_eq!(sorted_titles_in(&path), one.titles());
}

#[cfg(target_os = "linux")]
mod linux {
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;

    fn set_mode(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    /// Changes from there come in all the same (SYNC-30).
    #[test]
    fn a_target_that_may_not_be_changed_is_still_read() {
        let family = Family::new();
        let mut two = family.device("second", &["one"]);
        two.enter("elsewhere");
        two.sync_well();
        let mut one = family.device("first", &["one", "two"]);
        let path = family.target("one");
        set_mode(path.parent().unwrap(), 0o500);
        let target = sync_with_the_other(&mut one, &family, "here");
        assert_eq!(target.state, TargetState::Asked(Status::ReadOnly));
        assert_eq!(one.titles(), ["elsewhere", "here"]);
        assert_eq!(titles_in(&path), ["elsewhere"]);
        set_mode(path.parent().unwrap(), 0o700);
        one.sync_well();
        assert_eq!(sorted_titles_in(&path), ["elsewhere", "here"]);
    }

    #[test]
    fn a_target_that_may_not_be_read_is_left_alone() {
        let family = Family::new();
        let mut one = family.device("first", &["one", "two"]);
        one.enter("before");
        one.sync_well();
        let path = family.target("one");
        let folder = path.parent().unwrap().to_owned();
        for (place, mode) in [(&path, 0o600), (&folder, 0o700)] {
            set_mode(place, 0o000);
            let title = format!("{mode}");
            let target = sync_with_the_other(&mut one, &family, &title);
            set_mode(place, mode);
            // The present file is still the known one, so it may be replaced
            // without having been read.
            if target.state != TargetState::Asked(Status::Synced) {
                assert_eq!(target.state, failed(TargetError::NotAllowed));
            }
            one.sync_well();
            assert_eq!(sorted_titles_in(&path), one.titles());
        }
    }

    #[test]
    fn a_link_to_the_working_copy_is_no_target() {
        let family = Family::new();
        let mut one = family.device("first", &["one", "two"]);
        symlink(&one.path, family.target("one")).unwrap();
        let target = sync_with_the_other(&mut one, &family, "here");
        assert_eq!(target.state, TargetState::IsWorkingCopy);
        // The same for the other way round.
        let link = family.folder.path().join("link.kdbx");
        symlink(family.target("two"), &link).unwrap();
        one.session = Session::new(link.clone());
        one.config = Config::default();
        one.path = link;
        one.unlock();
        one.add_target(&family.target("two"));
        assert_eq!(codes(&one.sync()), ["target-is-working-copy"]);
    }
}
