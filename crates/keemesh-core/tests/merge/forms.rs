//! The same version of an entry in two forms: with other marks for protection,
//! or with another place and other uses (SYNC-16, SYNC-23).

use keemesh_core::{
    edit::{change_entry, delete_permanently, move_to},
    kdbx::Attachment,
    model::{AttachedFile, Database, EntryVersion, Unknown},
    secret::SecretBytes,
};

use crate::{
    checks::{changed, merged, versions, with},
    example::{at, current, database, entry, uuid},
};

/// Marks for protection are no content. If they are the only difference, what
/// is protected on one side is protected.
#[test]
fn protected_wins() {
    let mark = |name: &'static str, is_protected: bool| {
        with(move |own| {
            let version = &mut own.entry_mut(uuid(10)).unwrap().current;
            version.set_field("PIN", "1234".into(), is_protected);
            version.set_field("Other", "x".into(), name == "Other");
        })
    };
    let merged = merged(&mark("PIN", true), &mark("Other", false));
    let version = current(&merged.database, 10);
    let field = |name: &str| {
        version
            .fields
            .iter()
            .find(|field| field.name.expose() == name)
    };
    assert!(field("PIN").unwrap().protected);
    assert!(field("Other").unwrap().protected);
    assert_eq!(merged.log, Default::default());
    assert_eq!(versions(&merged.database, 10).len(), 2);
    // Both files lack one of the marks.
    assert!(!merged.local.is_empty() && !merged.remote.is_empty());
}

/// Programs set the flag of an attachment differently when they save a file, and
/// no time says so. Then all versions with attachments are different in both
/// files, and only in that.
#[test]
fn attachments_with_other_flags() {
    let make = |is_protected: bool| {
        with(|own| {
            let entry = own.entry_mut(uuid(10)).unwrap();
            let file = |content: &str| AttachedFile {
                name: "note.txt".into(),
                content: Attachment::new(
                    SecretBytes::from(content.as_bytes().to_vec()),
                    is_protected,
                ),
                unknown: Unknown::default(),
            };
            entry.current.attachments = vec![file("current")];
            let mut earlier = entry.current.clone();
            earlier.attachments = vec![file("earlier")];
            earlier.times.as_mut().unwrap().last_modified = at(-920).into();
            entry.history.get_or_insert_default().versions.push(earlier);
        })
    };
    let (with_flag, without) = (make(true), make(false));
    let merged = merged(&with_flag, &without);
    assert!(merged.database == with_flag);
    assert!(merged.local.is_empty() && !merged.remote.is_empty());
    assert_eq!(merged.log, Default::default());
}

/// The clock of one device is behind, so its current version counts as older
/// than one that it has in its history. That one is the current version of the
/// other side and of the result. It keeps the mark that only the history has.
#[test]
fn a_mark_in_the_history_of_the_losing_side_stays() {
    let versions = |is_protected: bool| {
        let mut version = entry(10).current;
        version.set_field("PIN", "1234".into(), is_protected);
        version.times.as_mut().unwrap().last_modified = at(50).into();
        version
    };
    let winner = with(|own| own.entry_mut(uuid(10)).unwrap().current = versions(false));
    let loser = with(|own| {
        let entry = own.entry_mut(uuid(10)).unwrap();
        entry.current.set_field("Title", "behind".into(), false);
        entry.current.times.as_mut().unwrap().last_modified = at(40).into();
        let history = entry.history.get_or_insert_default();
        history.versions.push(versions(true));
    });
    let merged = merged(&winner, &loser);
    let entry = merged.database.entry(uuid(10)).unwrap();
    let pin = |version: &EntryVersion| version.field("PIN").is_some_and(|field| field.protected);
    assert!(pin(&entry.current));
    assert!(!entry.earlier_versions().iter().any(pin));
    assert_eq!(merged.log.changed_on_both_sides.len(), 1);
}

/// The current version can be in the history of its own entry, there with a
/// mark that it does not have itself.
#[test]
fn a_mark_in_the_history_that_the_current_version_lacks() {
    let make = |moved: i64| {
        with(|own| {
            let entry = own.entry_mut(uuid(10)).unwrap();
            entry.current.set_field("PIN", "1234".into(), false);
            let mut earlier = entry.current.clone();
            earlier.fields.last_mut().unwrap().protected = true;
            earlier.times.as_mut().unwrap().location_changed = at(moved).into();
            entry.history.get_or_insert_default().versions.push(earlier);
        })
    };
    let merged = merged(&make(1), &make(2));
    let entry = merged.database.entry(uuid(10)).unwrap();
    let earlier = entry.earlier_versions().iter();
    let mut earlier = earlier.filter(|version| changed(version) == changed(&entry.current));
    assert!(earlier.any(|version| version.field("PIN").unwrap().protected));
}

/// The current version can be in the history of its own entry a second time. That
/// one keeps the place and the uses that it has there, also if both sides have
/// the same current version already.
#[test]
fn the_current_version_in_its_own_history_keeps_its_form() {
    let local = with(|own| {
        let entry = own.entry_mut(uuid(10)).unwrap();
        let mut earlier = entry.current.clone();
        earlier.times.as_mut().unwrap().location_changed = at(-5000).into();
        entry.history.get_or_insert_default().versions.push(earlier);
        entry.current.times.as_mut().unwrap().location_changed = at(5).into();
    });
    let remote = with(|own| {
        let entry = own.entry_mut(uuid(10)).unwrap();
        entry.current.set_field("Title", "older".into(), false);
        entry.current.times.as_mut().unwrap().last_modified = at(-920).into();
    });
    let merged = merged(&local, &remote);
    let entry = merged.database.entry(uuid(10)).unwrap();
    let is_same = |own: &&EntryVersion| changed(own) == changed(&entry.current);
    let earlier = entry.earlier_versions().iter().find(is_same).unwrap();
    let moved = |own: &EntryVersion| own.times.as_ref().unwrap().location_changed.get();
    assert_eq!(moved(earlier), Some(at(-5000)));
    assert_eq!(moved(&entry.current), Some(at(5)));
}

/// An entry that was moved before it was changed has its old version with the
/// new place in the history. The other device has the same version with the
/// old place.
#[test]
fn the_newest_form_of_a_version_stays() {
    let old = database();
    let mut new = old.clone();
    move_to(&mut new, uuid(10), uuid(5), None, at(5)).unwrap();
    let mut version = current(&new, 10).clone();
    version.set_field("Title", "new".into(), false);
    assert_eq!(change_entry(&mut new, uuid(10), version, at(10)), Ok(true));
    let merged = merged(&old, &new);
    assert!(merged.database == new);
    assert!(merged.remote.is_empty());
}

/// A file can have the same version several times, also with other places. It says
/// nothing more than once. That is no change, so nobody writes a file for it.
#[test]
fn a_version_that_is_there_again_and_again_stays_once() {
    let history = |own: &mut Database, order: &[(&str, i64, i64)]| {
        let entry = own.entry_mut(uuid(10)).unwrap();
        let versions = order.iter().map(|(title, changed, moved)| {
            let mut version = entry.current.clone();
            version.set_field("Title", (*title).into(), false);
            let times = version.times.as_mut().unwrap();
            times.last_modified = at(*changed).into();
            times.location_changed = at(*moved).into();
            version
        });
        let versions = versions.collect();
        entry.history.as_mut().unwrap().versions = versions;
    };
    let (one, two) = (("one", -30, -900), ("two", -20, -900));
    let moved = ("two", -20, -10);
    let plain = with(|own| history(own, &[one, moved]));
    let repeated = with(|own| history(own, &[one, two, one, moved, one]));
    let used = {
        let mut used = repeated.clone();
        let times = &mut used.entry_mut(uuid(10)).unwrap().current.times;
        times.as_mut().unwrap().usage_count = 77.into();
        used
    };
    for (one, two) in [(&plain, &repeated), (&repeated, &used), (&plain, &used)] {
        for (local, remote) in [(one, two), (two, one)] {
            let merged = merged(local, remote);
            let history = |own: &Database| own.entry(uuid(10)).unwrap().earlier_versions().to_vec();
            assert!(history(&merged.database) == history(&plain));
            assert!(merged.local.is_empty() && merged.remote.is_empty());
            assert_eq!(merged.log, Default::default());
        }
    }
}

/// An entry that comes back after its deletion gets a later time. Its history is put
/// together at once, or the next merge would still find something to do there.
#[test]
fn a_repeated_version_of_an_entry_that_comes_back() {
    let old = with(|own| {
        let entry = own.entry_mut(uuid(10)).unwrap();
        let mut version = entry.current.clone();
        version.set_field("Title", "Earlier".into(), false);
        version.times.as_mut().unwrap().last_modified = at(-30).into();
        entry.history.as_mut().unwrap().versions = vec![version.clone(), version];
    });
    let mut changed = old.clone();
    let moved = move_to(&mut changed, uuid(10), uuid(4), None, at(20));
    assert_eq!(moved, Ok(true));
    let mut deleted = old;
    delete_permanently(&mut deleted, uuid(10), at(10)).unwrap();
    for (local, remote) in [(&changed, &deleted), (&deleted, &changed)] {
        let result = merged(local, remote).database;
        let versions = versions(&result, 10);
        assert_eq!(versions.len(), 2);
        assert_eq!(versions[0].1, Some(11));
    }
}
