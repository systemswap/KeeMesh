//! The working copy, if somebody else has been there (DB-09).

use keemesh_core::{
    edit,
    model::{Uuid, Value},
};

use super::*;
use crate::{
    Error, FileState, SaveReport,
    testing::{OLD_FORMAT, OLD_FORMAT_PASSWORD, UNPROVEN},
};

/// Even without a target.
#[test]
fn the_changes_of_another_program_are_merged() {
    let family = Family::new();
    for targets in [&[][..], &["one"]] {
        let name = format!("first{}", targets.len());
        let mut one = family.device(&name, targets);
        save_with_other_program(&one.path, PASSWORD, adding("elsewhere"));
        add(&mut one.session, "here");
        let result = one.sync_well();
        assert_eq!(one.titles(), ["elsewhere", "here"]);
        assert_eq!(sorted_titles_in(&one.path), ["elsewhere", "here"]);
        assert_eq!(result.saved, Some(SaveReport::Done));
        // The user hears of it.
        assert_eq!(result.summary.changes.objects.len(), 1);
        assert!(one.session.is_saved());
        assert_eq!(one.session.path(), one.path);
        let look = one.session.look_job().unwrap().run();
        assert_eq!(look, Ok(FileState::Unchanged));
    }
    assert_eq!(
        sorted_titles_in(&family.target("one")),
        ["elsewhere", "here"]
    );
}

/// Every save gives other bytes, and all devices would send files to each other
/// for ever (SYNC-12).
#[test]
fn a_foreign_file_with_everything_stays() {
    let family = Family::new();
    let mut one = family.device("first", &["one"]);
    one.enter("here");
    save_with_other_program(&one.path, PASSWORD, adding("elsewhere"));
    let foreign = fs::read(&one.path).unwrap();
    let result = one.sync_well();
    assert_eq!(result.saved, None);
    assert_eq!(one.titles(), ["elsewhere", "here"]);
    assert_eq!(fs::read(&one.path).unwrap(), foreign);
    assert_eq!(fs::read(family.target("one")).unwrap(), foreign);
    // The session saves over it from now on.
    one.enter("later");
    assert_eq!(titles_in(&one.path).len(), 3);
}

/// Another program leaves out what it does not know, and it keeps fewer earlier
/// versions. For a target that is no reason to write it, but this is the only file
/// of this device: what it lacks would be gone when the program ends.
#[test]
fn what_another_program_leaves_out_is_written_again() {
    type Change = fn(&mut Database);
    type Part = fn(&Database) -> bool;
    let parts: [(Change, Part, Change); 3] = [
        (
            |own| own.root.tags = Some("one;two".into()),
            |own| own.root.tags.is_some(),
            |own| own.root.tags = None,
        ),
        (
            |own| own.meta.master_key_changed = Time::now().into(),
            |own| own.meta.master_key_changed.get().is_some(),
            |own| own.meta.master_key_changed = Value::Absent,
        ),
        (
            |own| {
                let entry = &own.root.entries[0].current;
                let (uuid, mut version) = (entry.uuid, entry.clone());
                version.set_field("Title", "later".into(), false);
                let later = Time::from_seconds(Time::now().seconds() + 5);
                edit::change_entry(own, uuid, version, later).unwrap();
            },
            |own| own.root.entries[0].earlier_versions().len() == 1,
            |own| {
                own.meta.history_max_items = 0.into();
                own.root.entries[0].history = None;
            },
        ),
    ];
    for (number, (add, has_part, leave_out)) in parts.into_iter().enumerate() {
        let family = Family::new();
        let mut one = family.device(&format!("first{number}"), &["one"]);
        one.enter("here");
        let change = one.session.change(|database, _| {
            add(database);
            Ok(())
        });
        change.unwrap();
        one.save();
        one.sync_well();
        save_with_other_program(&one.path, PASSWORD, |database, _| {
            assert!(has_part(database));
            leave_out(database);
        });
        let result = one.sync_well();
        assert_eq!(result.saved, Some(SaveReport::Done), "{number}");
        for path in [&one.path, &family.target("one")] {
            let session = testing::open(path);
            assert!(has_part(session.database().unwrap()), "{number}");
        }
        // And then nothing is new any more.
        let file = fs::read(&one.path).unwrap();
        let result = one.sync_well();
        assert!(!result.targets[0].has_written && result.saved.is_none());
        assert_eq!(fs::read(&one.path).unwrap(), file);
    }
}

/// Somebody has put back an older file. What it lacks is written again, and so
/// is what only it has.
#[test]
fn an_older_working_copy_gets_everything_again() {
    let family = Family::new();
    let mut one = family.device("first", &["one"]);
    one.enter("first");
    let old = fs::read(&one.path).unwrap();
    one.enter("second");
    one.sync_well();
    fs::write(&one.path, &old).unwrap();
    let result = one.sync_well();
    assert_eq!(result.saved, Some(SaveReport::Done));
    assert_eq!(sorted_titles_in(&one.path), ["first", "second"]);
}

/// A save that began before the merge does not have what was merged.
#[test]
fn an_earlier_save_does_not_replace_the_merged_file() {
    let family = Family::new();
    let mut one = family.device("first", &[]);
    add(&mut one.session, "here");
    let early = one.session.save_job().unwrap().unwrap();
    save_with_other_program(&one.path, PASSWORD, adding("elsewhere"));
    one.sync_well();
    let merged = fs::read(&one.path).unwrap();
    one.session.saved(early.run().unwrap());
    assert_eq!(fs::read(&one.path).unwrap(), merged);
    assert!(one.session.is_saved());
}

/// The same if the merge has changed nothing in memory: the file has lost
/// something and gets a new number.
#[test]
fn an_earlier_save_does_not_follow_an_accepted_file() {
    let family = Family::new();
    let mut one = family.device("first", &[]);
    let old = fs::read(&one.path).unwrap();
    one.enter("here");
    add(&mut one.session, "there");
    let early = one.session.save_job().unwrap().unwrap();
    fs::write(&one.path, &old).unwrap();
    // The medium is full, so that the merged state is not written.
    one.watch = Some(Arc::new(|step| match step {
        crate::storage::Step::Create => Err(std::io::ErrorKind::StorageFull.into()),
        _ => Ok(()),
    }));
    let result = one.sync();
    let full = Error::Write(std::io::ErrorKind::StorageFull);
    assert_eq!(result.problem, Some(full));
    let _ = one.session.saved(early.run().unwrap());
    // Nothing is taken for saved that is not.
    assert!(!one.session.is_saved());
    one.watch = None;
    one.sync_well();
    assert_eq!(sorted_titles_in(&one.path), ["here", "there"]);
}

#[test]
fn a_working_copy_that_cannot_be_opened_stays() {
    let family = Family::new();
    let mut one = family.device("first", &["one"]);
    let good = fs::read(&one.path).unwrap();
    save_with_other_settings(&one.path, PASSWORD, "another", |_| {}, |_, _| {});
    let other_key = fs::read(&one.path).unwrap();
    for (content, code) in [
        (&other_key[..], "wrong-key"),
        (&good[..good.len() - 1], "damaged-block-frame"),
        (b"no database", "not-kdbx"),
        (b"", "damaged-header"),
    ] {
        fs::write(&one.path, content).unwrap();
        let result = one.sync();
        let problem = result.problem.as_ref().map(Error::code);
        assert_eq!(problem, Some(code));
        assert_eq!(codes(&result), ["working-copy"]);
        assert_eq!(result.follow_up(), FollowUp::User);
        assert_eq!(fs::read(&one.path).unwrap(), content);
        assert!(!family.target("one").exists());
    }
}

#[test]
fn a_working_copy_that_is_gone_is_written_again() {
    let family = Family::new();
    let mut one = family.device("first", &["one"]);
    one.enter("here");
    one.sync_well();
    fs::remove_file(&one.path).unwrap();
    let result = one.sync_well();
    assert_eq!(result.saved, Some(SaveReport::Recreated));
    assert_eq!(titles_in(&one.path), ["here"]);
}

/// The user has saved while the file was a foreign one, and goes on in another
/// file. The sync of the first one ends.
#[test]
fn a_file_with_another_name_is_for_the_next_sync() {
    let family = Family::new();
    let mut one = family.device("first", &["one"]);
    let mut is_done = false;
    let result = one.sync_while(|session, _| {
        if !is_done {
            is_done = true;
            fs::write(session.path(), "no database").unwrap();
            add(session, "here");
            let job = session.save_job().unwrap().unwrap();
            let report = session.saved(job.run().unwrap());
            assert!(matches!(report, SaveReport::SavedBeside(_)));
        }
    });
    assert_eq!(result.unwrap().problem, Some(Error::Changed));
    let original = one.session.original_path().unwrap().to_owned();
    let beside = one.session.path().to_owned();
    assert_ne!(original, beside);
    one.config.register_beside(&original, &beside);
    // Both files are still there, and the targets go on with the new one.
    one.sync_well();
    assert_eq!(titles_in(&beside), ["here"]);
    assert_eq!(fs::read(&original).unwrap(), b"no database");
    assert_eq!(titles_in(&family.target("one")), ["here"]);
}

/// The user saves while a sync is running, and another program has changed the file.
/// The save and the sync find it both.
#[test]
fn a_save_during_a_sync_merges_as_well() {
    let family = Family::new();
    for has_saved_again in [false, true] {
        let mut one = family.device(&format!("first{has_saved_again}"), &["one"]);
        let mut is_done = false;
        let result = one.sync_while(|session, _| {
            if is_done {
                return;
            }
            is_done = true;
            save_with_other_program(session.path(), PASSWORD, adding("elsewhere"));
            add(session, "here");
            let job = session.save_job().unwrap().unwrap();
            let report = session.saved(job.run().unwrap());
            assert_eq!(report, SaveReport::Merged { has_news: true });
            if has_saved_again {
                let job = session.save_job().unwrap().unwrap();
                assert_eq!(session.saved(job.run().unwrap()), SaveReport::Done);
            }
        });
        assert_eq!(result.unwrap().problem, None);
        for path in [&one.path, &family.target("one")] {
            let titles = sorted_titles_in(path);
            assert!(titles.contains(&"here".to_owned()), "{titles:?}");
            assert!(titles.contains(&"elsewhere".to_owned()), "{titles:?}");
        }
        assert!(one.session.is_saved());
        assert_eq!(one.session.original_path(), None);
    }
}

/// What was merged could not be saved, so nothing is merged (KDBX-02).
#[test]
fn a_working_copy_of_the_old_format_is_converted_only_with_consent() {
    let family = Family::new();
    let path = family.working_copy("first");
    fs::write(&path, OLD_FORMAT).unwrap();
    let mut one = family.device_with("first", OLD_FORMAT_PASSWORD, &["one"]);
    let request = one.request();
    let refused = one.session.sync_job(request);
    assert_eq!(refused.unwrap_err(), Error::OldFormat);
    assert!(!one.session.is_syncing());
    assert_eq!(fs::read(&path).unwrap(), OLD_FORMAT);
    assert!(!family.target("one").exists());

    one.session.allow_conversion();
    one.sync_well();
    assert_eq!(fs::read(family.target("one")).unwrap(), OLD_FORMAT);
    one.session
        .change(|database, now| add_to(database, "new", now))
        .unwrap();
    one.agreed.conversion = true;
    one.sync_well();
    assert!(!side::is_old_format(&fs::read(&path).unwrap()).unwrap());
}

/// Somebody has put back the file from before the conversion. It does not count
/// as known: the next save would convert it without asking.
#[test]
fn a_foreign_working_copy_of_the_old_format_stays() {
    let family = Family::new();
    let path = family.working_copy("first");
    fs::write(&path, OLD_FORMAT).unwrap();
    // From before the conversion, which was in another session.
    save_with_other_program(&path, OLD_FORMAT_PASSWORD, adding("new"));
    let mut one = family.device_with("first", OLD_FORMAT_PASSWORD, &["one"]);
    fs::write(&path, OLD_FORMAT).unwrap();
    let result = one.sync();
    assert_eq!(result.problem, Some(Error::OldFormat));
    assert_eq!(result.follow_up(), FollowUp::User);
    assert!(result.summary.changes.is_empty());
    assert_eq!(fs::read(&path).unwrap(), OLD_FORMAT);
    let look = one.session.look_job().unwrap().run();
    assert_eq!(look, Ok(FileState::Changed));
    one.session.allow_conversion();
    one.sync_well();
    assert!(!side::is_old_format(&fs::read(&path).unwrap()).unwrap());
}

/// The file at the target has everything, but is not in order.
#[test]
fn a_target_with_repeated_identifiers_gets_the_repaired_file() {
    let family = Family::new();
    let mut one = family.device("first", &["one"]);
    let mut two = family.device("second", &["one"]);
    one.session
        .change(|database, now| {
            for title in ["one", "twin"] {
                add_to(database, title, now)?;
            }
            for entry in &mut database.root.entries {
                entry.current.uuid = Uuid::from_bytes([7; 16]);
            }
            Ok(())
        })
        .unwrap();
    one.save();
    one.sync_well();
    assert!(two.sync_well().targets[0].has_written);
    assert_eq!(two.titles(), ["one", "twin"]);
    one.sync_well();
    assert!(!two.sync_well().targets[0].has_written);
    assert_eq!(one.titles(), ["one", "twin"]);
}

#[test]
fn a_database_that_can_only_be_read_is_not_synced() {
    let family = Family::new();
    let mut two = family.device("second", &["one"]);
    let path = family.working_copy("first");
    fs::write(&path, UNPROVEN).unwrap();
    let mut one = family.device("first", &["one"]);
    let request = one.request();
    let refused = one.session.sync_job(request);
    assert_eq!(refused.unwrap_err(), Error::ReadOnly);
    assert!(!one.session.is_syncing());

    // As a target it is no better: its content is perhaps wrong.
    fs::write(family.target("one"), UNPROVEN).unwrap();
    let before = two.titles();
    let result = two.sync();
    assert!(matches!(
        result.targets[0].state,
        TargetState::Asked(Status::Failed(_))
    ));
    assert_eq!(two.titles(), before);
    assert_eq!(fs::read(family.target("one")).unwrap(), UNPROVEN);
}

/// Two objects with one identifier make a merge impossible. Both sides repair
/// that in the same way.
#[test]
fn repeated_identifiers_are_repaired_on_both_sides() {
    let family = Family::new();
    let mut one = family.device("first", &["one"]);
    let repeat = |title: &'static str| {
        move |database: &mut Database, now: Time| {
            add_to(database, title, now).unwrap();
            add_to(database, "twin", now).unwrap();
            let uuid = Uuid::from_bytes([7; 16]);
            for entry in &mut database.root.entries {
                entry.current.uuid = uuid;
            }
        }
    };
    one.session
        .change(|database, now| {
            repeat("one")(database, now);
            Ok(())
        })
        .unwrap();
    one.save();
    one.sync_well();
    let target = family.target("one");
    save_with_other_program(&target, PASSWORD, adding("elsewhere"));
    one.sync_well();
    assert_eq!(one.titles(), ["elsewhere", "one", "twin"]);
    assert_eq!(sorted_titles_in(&target), ["elsewhere", "one", "twin"]);
    let database = one.session.database().unwrap();
    let mut uuids: Vec<_> = database.entries().map(|entry| entry.uuid()).collect();
    uuids.sort();
    uuids.dedup();
    assert_eq!(uuids.len(), 3);
    // It comes to rest.
    assert!(!one.sync_well().targets[0].has_written);
}
