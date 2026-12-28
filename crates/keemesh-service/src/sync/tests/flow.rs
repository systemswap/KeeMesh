//! The ordinary ways of a sync, and the questions on it.

use keemesh_core::{
    crypto::{AesKdf, KdfParams},
    model::Value,
};
use keemesh_sync::fingerprint::Checksum;

use super::*;
use crate::{
    SaveReport,
    testing::{OLD_FORMAT, OLD_FORMAT_PASSWORD},
};

#[test]
fn changes_go_from_one_device_to_the_other() {
    let family = Family::new();
    let mut one = family.device("first", &["one"]);
    let mut two = family.device("second", &["one"]);
    one.enter("from one");
    let first = one.sync_well();
    assert!(first.targets[0].has_written && first.saved.is_none());
    assert!(first.targets[0].needs_look);
    // The bytes of the working copy (SYNC-26a).
    let target = family.target("one");
    assert_eq!(fs::read(&target).unwrap(), fs::read(&one.path).unwrap());

    two.enter("from two");
    let second = two.sync_well();
    assert_eq!(two.titles(), ["from one", "from two"]);
    assert_eq!(second.saved, Some(SaveReport::Done));
    assert_eq!(second.summary.changes.objects.len(), 1);
    assert!(two.session.is_saved());

    one.sync_well();
    assert_eq!(one.titles(), ["from one", "from two"]);
    // Now everybody has everything, and nobody writes any more.
    for _ in 0..2 {
        for device in [&mut two, &mut one] {
            let working_copy = fs::read(&device.path).unwrap();
            let result = device.sync_well();
            assert!(!result.targets[0].has_written && result.saved.is_none());
            assert!(result.summary.changes.is_empty());
            assert_eq!(fs::read(&device.path).unwrap(), working_copy);
        }
    }
    assert_eq!(sorted_titles_in(&target), ["from one", "from two"]);
}

#[test]
fn the_time_of_a_target_is_that_of_its_last_success() {
    let family = Family::new();
    let mut one = family.device("first", &["one", "two"]);
    let times = |device: &Device| {
        let targets = device.config.targets(device.session.path()).iter();
        targets
            .map(|target| target.last_synced())
            .collect::<Vec<_>>()
    };
    assert_eq!(times(&one), [None, None]);
    fs::remove_dir(family.target("two").parent().unwrap()).unwrap();
    let result = one.sync();
    assert_eq!(codes(&result), ["synced", "target-no-folder"]);
    let now = SystemTime::now();
    one.config.note_sync(&one.session, &result, now);
    assert_eq!(times(&one), [Some(now), None]);
    fs::remove_dir_all(family.target("one").parent().unwrap()).unwrap();
    assert_eq!(codes(&one.sync()), ["target-no-folder"; 2]);
    assert_eq!(times(&one), [Some(now), None]);
}

/// What comes from the second target goes to the first one in the same sync
/// (SYNC-33).
#[test]
fn news_from_one_target_goes_to_the_other() {
    let family = Family::new();
    let mut one = family.device("first", &["one", "two"]);
    let mut two = family.device("second", &["two"]);
    one.enter("from one");
    one.sync_well();
    two.enter("from two");
    two.sync_well();
    let result = one.sync_well();
    // The second one has everything already.
    assert!(result.targets[0].has_written && !result.targets[1].has_written);
    for target in ["one", "two"] {
        let titles = sorted_titles_in(&family.target(target));
        assert_eq!(titles, ["from one", "from two"], "{target}");
    }
}

#[test]
fn two_targets_can_be_the_same_file() {
    let family = Family::new();
    let mut one = family.device("first", &["one"]);
    one.add_target(&family.target("one"));
    let mut two = family.device("second", &["one"]);
    for round in 0..3 {
        one.enter(&format!("one {round}"));
        one.sync_well();
        two.enter(&format!("two {round}"));
        two.sync_well();
    }
    one.sync_well();
    assert_eq!(one.titles().len(), 6);
    assert_eq!(one.titles(), two.titles());
    let written = |device: &mut Device| {
        let result = device.sync_well();
        result.targets.iter().any(|target| target.has_written)
    };
    assert!(!written(&mut one) && !written(&mut two) && !written(&mut one));
}

/// The clock of a file system and the size are the same for both, but not the
/// content.
#[test]
fn a_change_right_after_a_sync_is_noticed() {
    let family = Family::new();
    let mut one = family.device("first", &["one"]);
    let mut two = family.device("second", &["one"]);
    for round in 0..5 {
        two.sync_well();
        one.enter(&format!("{round}"));
        one.sync_well();
        two.sync_well();
        assert_eq!(two.titles().len(), round + 1);
    }
}

#[test]
fn a_file_of_another_program_has_another_salt() {
    let family = Family::new();
    let mut one = family.device("first", &["one"]);
    one.enter("from one");
    one.sync_well();
    let target = family.target("one");
    save_with_other_program(&target, PASSWORD, adding("from elsewhere"));
    one.sync_well();
    assert_eq!(one.titles(), ["from elsewhere", "from one"]);
    // It has everything, so nobody replaces it.
    let before = fs::read(&target).unwrap();
    one.sync_well();
    assert_eq!(fs::read(&target).unwrap(), before);
}

/// The next save goes with the new key derivation (SYNC-20a).
#[test]
fn other_settings_of_the_file_are_taken_over() {
    let family = Family::new();
    let mut one = family.device("first", &["one"]);
    one.sync_well();
    let target = family.target("one");
    let kdf = KdfParams::Aes(AesKdf {
        salt: [0; 32],
        rounds: 7,
    });
    save_with_other_settings(
        &target,
        PASSWORD,
        PASSWORD,
        |settings| settings.kdf = kdf.clone(),
        |database, now| {
            let later = Time::from_unix(now.to_unix().unwrap() + 10).unwrap();
            database.meta.settings_changed = Value::Known(later);
        },
    );
    one.sync_well();
    one.enter("later");
    one.sync_well();
    for path in [&one.path, &target] {
        let data = fs::read(path).unwrap();
        let file = LockedFile::read(&data, &Limits::DESKTOP).unwrap();
        let KdfParams::Aes(kdf) = file.header().kdf() else {
            panic!("it is another kind");
        };
        assert_eq!(kdf.rounds, 7);
        assert_eq!(titles_in(path), ["later"]);
    }
}

#[test]
fn another_master_key_is_a_question() {
    let family = Family::new();
    let mut one = family.device("first", &["one", "two"]);
    one.sync_well();
    let target = family.target("one");
    save_with_other_settings(&target, PASSWORD, "another", |_| {}, adding("elsewhere"));
    let before = fs::read(&target).unwrap();
    one.enter("from one");
    let result = one.sync();
    assert_eq!(codes(&result), ["confirm-master-key", "synced"]);
    assert_eq!(fs::read(&target).unwrap(), before);
    assert_eq!(one.titles(), ["from one"]);
    assert_eq!(one.statuses(), ["confirm-master-key", "synced"]);
}

#[test]
fn a_file_from_the_future_is_a_question() {
    let family = Family::new();
    let mut one = family.device("first", &["one"]);
    one.sync_well();
    let target = family.target("one");
    save_with_other_program(&target, PASSWORD, |database, now| {
        let later = Time::from_unix(now.to_unix().unwrap() + 200_000).unwrap();
        add_to(database, "from the future", later).unwrap();
    });
    let before = fs::read(&target).unwrap();
    assert_eq!(codes(&one.sync()), ["confirm-future"]);
    assert_eq!(fs::read(&target).unwrap(), before);
    assert_eq!(one.titles(), [""; 0]);
    one.agreed.other_clock = true;
    one.sync_well();
    assert_eq!(one.titles(), ["from the future"]);
}

/// Without the answer the file is only read (KDBX-02a). Both files are the same
/// database here, one of them converted.
#[test]
fn a_target_of_the_old_format_is_converted_only_with_consent() {
    let family = Family::new();
    let target = family.target("one");
    fs::write(&target, OLD_FORMAT).unwrap();
    let path = family.working_copy("first");
    fs::write(&path, OLD_FORMAT).unwrap();
    save_with_other_program(&path, OLD_FORMAT_PASSWORD, adding("new"));
    let mut one = family.device_with("first", OLD_FORMAT_PASSWORD, &["one"]);
    let result = one.sync();
    assert_eq!(codes(&result), ["confirm-conversion"]);
    assert_eq!(fs::read(&target).unwrap(), OLD_FORMAT);

    // Something new from there is taken all the same.
    one.agreed.conversion = true;
    one.sync_well();
    assert!(!side::is_old_format(&fs::read(&target).unwrap()).unwrap());
    // Now it is nobody's question any more.
    one.agreed.conversion = false;
    one.enter("later");
    one.sync_well();
}

#[test]
fn a_file_that_disappeared_is_created_again_only_with_consent() {
    let family = Family::new();
    let mut one = family.device("first", &["one"]);
    one.enter("from one");
    one.sync_well();
    let target = family.target("one");
    fs::remove_file(&target).unwrap();
    for _ in 0..2 {
        assert_eq!(codes(&one.sync()), ["target-missing"]);
        assert!(!target.exists());
    }
    one.agreed.create_again = true;
    one.sync_well();
    assert_eq!(titles_in(&target), ["from one"]);
}

#[test]
fn a_damaged_file_is_never_overwritten() {
    let family = Family::new();
    let mut one = family.device("first", &["one", "two"]);
    one.enter("from one");
    one.sync_well();
    let target = family.target("one");
    let good = fs::read(&target).unwrap();
    let mut changed = good.clone();
    *changed.last_mut().unwrap() ^= 1;
    for damaged in [&[][..], &good[..good.len() / 2], b"no database", &changed] {
        fs::write(&target, damaged).unwrap();
        one.enter("more");
        assert_eq!(codes(&one.sync()), ["target-unreadable", "synced"]);
        assert_eq!(fs::read(&target).unwrap(), damaged);
    }
    one.agreed.replace_unreadable = true;
    one.sync_well();
    assert_eq!(sorted_titles_in(&target).len(), 5);
    // The damaged one is still there under another name (SYNC-29a).
    let folder = target.parent().unwrap();
    let files = fs::read_dir(folder).unwrap().map(|it| it.unwrap().path());
    let kept = files.map(|path| fs::read(path).unwrap());
    assert!(kept.into_iter().any(|content| content == changed));
}

#[test]
fn another_database_is_not_merged() {
    let family = Family::new();
    let mut one = family.device("first", &["one"]);
    let target = family.target("one");
    crate::testing::create(&target);
    let before = fs::read(&target).unwrap();
    assert_eq!(codes(&one.sync()), ["target-other-database"]);
    assert_eq!(fs::read(&target).unwrap(), before);
}

/// Changes the number of rounds in the header of a file. Nobody has derived a key
/// for it, and nobody will.
fn with_rounds(mut file: Vec<u8>, rounds: u64) -> Vec<u8> {
    // The type of the value, the length of its name, the name, and the length of
    // the number.
    let mark = b"\x05\x01\0\0\0R\x08\0\0\0";
    let place = file.windows(mark.len()).position(|part| part == mark);
    let place = place.unwrap() + mark.len();
    // The checksum of the header follows it.
    let is_end = |end: &usize| Checksum::of(&file[..*end]).as_bytes()[..] == file[*end..end + 32];
    let end = (place..file.len() - 32).find(is_end).unwrap();
    file[place..place + 8].copy_from_slice(&rounds.to_le_bytes());
    let checksum = Checksum::of(&file[..end]);
    file[end..end + 32].copy_from_slice(checksum.as_bytes());
    file
}

#[test]
fn an_expensive_key_is_a_question() {
    let family = Family::new();
    let mut one = family.device("first", &["one"]);
    one.sync_well();
    let target = family.target("one");
    let data = with_rounds(fs::read(&target).unwrap(), 100_000_000);
    fs::write(&target, &data).unwrap();
    let result = one.sync();
    assert_eq!(codes(&result), ["confirm-cost"]);
    assert_eq!(result.follow_up(), FollowUp::User);
    assert_eq!(fs::read(&target).unwrap(), data);
}
