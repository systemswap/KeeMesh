//! What a deletion on one side means for the objects of the other one
//! (SYNC-18, SYNC-18a).

use keemesh_core::{
    edit::{
        Deletion, GroupProperties, add_entry, change_entry, change_group, delete,
        delete_permanently, empty_recycle_bin, move_to, new_entry,
    },
    merge::{Change, ObjectKind},
    model::{Database, DeletedObject, DeletedObjects, Unknown, Value},
};

use crate::{
    checks::{changed, merged, rename, seconds, times_mut, with},
    example::{at, current, database, entries_of, group, groups_of, records, times, uuid, uuids},
};

fn without(object: u8, now: i64) -> Database {
    with(|own| assert_eq!(delete_permanently(own, uuid(object), at(now)), Ok(())))
}

fn changed_at(object: u8, now: i64) -> Database {
    with(|own| {
        let mut version = current(own, object).clone();
        version.set_field("Password", "changed".into(), true);
        assert_eq!(change_entry(own, uuid(object), version, at(now)), Ok(true));
    })
}

#[test]
fn a_deleted_object_is_gone_on_both_sides() {
    // An entry, an empty group, and a group with everything in it.
    for (object, entries, groups) in [(10, 1, 0), (5, 0, 1), (2, 3, 2)] {
        let deleted = without(object, 10);
        let merged = merged(&database(), &deleted);
        assert!(merged.database == deleted);
        let count = |kind| merged.local.count(kind, Change::Deleted);
        assert_eq!(
            (count(ObjectKind::Entry), count(ObjectKind::Group)),
            (entries, groups)
        );
        assert!(merged.remote.is_empty());
        assert_eq!(merged.log, Default::default());
    }
}

/// A change after the deletion, or in the same second, keeps the entry. The
/// record goes, because it would delete the entry at the next device.
#[test]
fn a_change_after_the_deletion_keeps_the_entry() {
    for (deleted, change, is_kept, time) in [
        (10, 20, true, 20),
        (10, 10, true, 11),
        (10, 9, false, 0),
        (20, 10, false, 0),
    ] {
        let merged = merged(&without(10, deleted), &changed_at(10, change));
        let entry = merged.database.entry(uuid(10));
        assert_eq!(entry.is_some(), is_kept, "{deleted} {change}");
        assert_eq!(records(&merged.database).is_empty(), is_kept);
        if let Some(entry) = entry {
            assert_eq!(changed(&entry.current), Some(time));
            assert_eq!(entry.current.text("Password"), "changed");
            assert_eq!(entry.earlier_versions().len(), 2);
        }
    }
}

/// Somebody takes an entry out of the recycle bin while another device empties
/// it. Other programs only look at the time of the last change, so the entry
/// gets one after the deletion.
#[test]
fn a_move_after_the_deletion_keeps_the_object() {
    let mut old = database();
    for object in [10, 4] {
        let deleted = delete(&mut old, uuid(object), "Bin", at(0));
        assert_eq!(deleted, Ok(Deletion::Recycled));
    }
    let mut emptied = old.clone();
    assert_eq!(empty_recycle_bin(&mut emptied, at(10)), Ok(3));
    let mut rescued = old.clone();
    for object in [10, 4] {
        let moved = move_to(&mut rescued, uuid(object), uuid(5), None, at(20));
        assert_eq!(moved, Ok(true));
    }
    let merged = merged(&emptied, &rescued);
    assert_eq!(entries_of(&merged.database, 5), uuids([10]));
    assert_eq!(groups_of(&merged.database, 5), uuids([4]));
    for object in [10, 4] {
        let times = times(&merged.database, object);
        assert_eq!(times.last_modified.get().map(seconds), Some(11));
        assert_eq!(times.location_changed.get().map(seconds), Some(20));
    }
    // What is in a group was taken back with it.
    assert_eq!(entries_of(&merged.database, 4), uuids([40]));
    assert_eq!(changed(current(&merged.database, 40)), Some(11));
    assert_eq!(records(&merged.database), []);
}

/// What somebody does with the group 2 while another device deletes it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Touch {
    Move,
    Rename,
}

impl Touch {
    const ALL: [Self; 2] = [Self::Move, Self::Rename];

    fn at(self, database: &mut Database, now: i64) {
        match self {
            Self::Move => {
                let moved = move_to(database, uuid(2), uuid(5), None, at(now));
                assert_eq!(moved, Ok(true));
            }
            Self::Rename => rename(database, 2, "new", now),
        }
    }

    /// The database with the group touched at this time.
    fn alone(self, now: i64) -> Database {
        with(|own| self.at(own, now))
    }

    /// Checks that the group is where it belongs, with everything in it.
    fn assert_all_there(self, database: &Database) {
        let (parent, groups) = match self {
            Self::Move => (5, uuids([2])),
            Self::Rename => (1, uuids([2, 4, 5])),
        };
        assert_eq!(groups_of(database, parent), groups, "{self:?}");
        let name = database.group(uuid(2)).unwrap().name();
        assert_eq!(name == "new", self == Self::Rename);
        assert_eq!(entries_of(database, 2), uuids([20, 21]), "{self:?}");
        assert_eq!(groups_of(database, 2), uuids([3]), "{self:?}");
        assert_eq!(entries_of(database, 3), uuids([30]), "{self:?}");
        assert_eq!(records(database), [], "{self:?}");
    }
}

/// One device deletes the group 2 for good, with the entries 20 and 21, the
/// group 3 in it and the entry 30 in that one. Another device moves the group or
/// gives it another name. What is in it has no new time then, whatever the
/// depth, but none of it is lost: the group stays, and nobody expects an empty
/// one.
#[test]
fn a_group_that_was_touched_after_its_deletion_keeps_everything_in_it() {
    for touch in Touch::ALL {
        for (time, is_kept) in [(9, false), (10, true), (20, true)] {
            let deleted = without(2, 10);
            let merged = merged(&deleted, &touch.alone(time)).database;
            if !is_kept {
                assert!(merged == deleted, "{touch:?}");
                continue;
            }
            touch.assert_all_there(&merged);
            // Otherwise other programs would delete it all with their records.
            for object in [2, 3, 20, 21, 30] {
                let changed = times(&merged, object).last_modified.get();
                let is_renamed = object == 2 && touch == Touch::Rename;
                let expected = if is_renamed { time.max(11) } else { 11 };
                assert_eq!(changed.map(seconds), Some(expected), "{touch:?} {object}");
            }
        }
    }
}

/// Who gives a group another name after its deletion wants its content as well,
/// and not an empty group.
#[test]
fn a_group_that_is_changed_after_its_deletion_keeps_everything_in_it() {
    let renamed = with(|own| {
        let group = own.group(uuid(2)).unwrap();
        let mut properties = GroupProperties::of(group).unwrap();
        properties.name = "Renamed".into();
        assert_eq!(change_group(own, uuid(2), &properties, at(20)), Ok(true));
    });
    let merged = merged(&without(2, 10), &renamed).database;
    assert_eq!(groups_of(&merged, 1), uuids([2, 4, 5]));
    assert_eq!(entries_of(&merged, 2), uuids([20, 21]));
    assert_eq!(groups_of(&merged, 2), uuids([3]));
    assert_eq!(entries_of(&merged, 3), uuids([30]));
    assert_eq!(records(&merged), []);
}

/// A third device was up to date with the deletion. Its records do not count
/// any more, a new deletion does.
#[test]
fn the_records_of_a_third_device_delete_nothing_again() {
    for touch in Touch::ALL {
        let deleted = without(2, 10);
        let first = merged(&deleted, &touch.alone(20)).database;
        let mut third = deleted.clone();
        let mut version = current(&third, 10).clone();
        version.set_field("Password", "changed".into(), true);
        change_entry(&mut third, uuid(10), version, at(30)).unwrap();
        for third in [&deleted, &third] {
            let merged = merged(&first, third);
            touch.assert_all_there(&merged.database);
            assert_eq!(merged.local.count(ObjectKind::Entry, Change::Deleted), 0);
            assert_eq!(merged.remote.count(ObjectKind::Entry, Change::New), 3);
        }
        // One that knows neither the deletion nor the change gets both.
        let merged = merged(&first, &database());
        touch.assert_all_there(&merged.database);
        assert!(merged.local.is_empty());
        let mut later = first.clone();
        delete_permanently(&mut later, uuid(2), at(40)).unwrap();
        let gone = self::merged(&later, &first).database;
        assert!(gone.group(uuid(2)).is_none() && gone.entry(uuid(30)).is_none());
    }
}

/// The merge gives a group that stays a time after its deletion. The next merge
/// must not take that for a later change and keep more than the first one: here
/// what was deleted a second after the group.
#[test]
fn a_rescued_group_rescues_as_much_the_next_time() {
    for (deleted, is_kept) in [(10, true), (11, true), (12, false)] {
        let mut other = without(2, 10);
        let records = &mut other.deleted_objects.as_mut().unwrap().objects;
        for record in records.iter_mut() {
            if [3, 30].map(uuid).contains(&record.uuid) {
                record.deleted = at(deleted).into();
            }
        }
        for touch in Touch::ALL {
            let mut own = touch.alone(10);
            let mut new = new_entry(&own).unwrap();
            new.uuid = uuid(99);
            add_entry(&mut own, uuid(3), new, at(5)).unwrap();
            // Merges twice and compares the results.
            let merged = merged(&other, &own);
            let expected: &[u8] = if is_kept { &[30, 99] } else { &[99] };
            let expected: Vec<_> = expected.iter().copied().map(uuid).collect();
            assert_eq!(entries_of(&merged.database, 3), expected, "{deleted}");
        }
    }
}

/// A group inside the deleted one was touched. The groups around it stay for its
/// sake, but what else was in them is gone.
#[test]
fn a_group_inside_a_deleted_one_keeps_only_its_own_content() {
    let renamed = with(|own| rename(own, 3, "new", 20));
    let merged = merged(&without(2, 10), &renamed);
    let database = &merged.database;
    assert_eq!(groups_of(database, 2), uuids([3]));
    assert_eq!(entries_of(database, 3), uuids([30]));
    assert_eq!(entries_of(database, 2), []);
    let mut gone = records(database);
    gone.sort_unstable();
    assert_eq!(gone, [20, 21].map(|number| (uuid(number), Some(at(10)))));
}

/// Touching a group rescues only what was deleted together with it.
#[test]
fn an_entry_that_was_deleted_alone_stays_deleted() {
    for touch in Touch::ALL {
        let touched = touch.alone(20);
        let merged = merged(&without(20, 10), &touched);
        assert_eq!(entries_of(&merged.database, 2), uuids([21]));
        // The entry left the group before the group was deleted.
        let mut deleted = database();
        move_to(&mut deleted, uuid(20), uuid(4), None, at(5)).unwrap();
        delete_permanently(&mut deleted, uuid(2), at(10)).unwrap();
        delete_permanently(&mut deleted, uuid(20), at(30)).unwrap();
        let merged = self::merged(&deleted, &touched);
        assert_eq!(entries_of(&merged.database, 2), uuids([21]));
        assert_eq!(entries_of(&merged.database, 3), uuids([30]));
    }
    // The same with the group 3, which the other side still has.
    let mut deleted = database();
    move_to(&mut deleted, uuid(3), uuid(5), None, at(5)).unwrap();
    delete_permanently(&mut deleted, uuid(2), at(10)).unwrap();
    delete_permanently(&mut deleted, uuid(30), at(15)).unwrap();
    let merged = merged(&deleted, &Touch::Rename.alone(20));
    assert_eq!(groups_of(&merged.database, 5), uuids([3]));
    assert_eq!(entries_of(&merged.database, 3), []);
    assert_eq!(entries_of(&merged.database, 2), uuids([20, 21]));
    // The other side does not know the group, so it has not deleted it.
    let moved = with(|own| {
        let mut new = group(90, &[], Vec::new());
        new.times.as_mut().unwrap().location_changed = at(5).into();
        own.root.groups.push(new);
        move_to(own, uuid(10), uuid(90), None, at(5)).unwrap();
        move_to(own, uuid(90), uuid(2), None, at(40)).unwrap();
        rename(own, 90, "new", 40);
    });
    let merged = self::merged(&without(10, 30), &moved);
    assert_eq!(entries_of(&merged.database, 90), []);
}

#[test]
fn an_object_without_times_is_kept() {
    for value in [Value::Absent, Value::Unreadable("then".into())] {
        let undated = with(|own| {
            let times = times_mut(own, 10);
            times.last_modified = value.clone();
            times.location_changed = value.clone();
        });
        let merged = merged(&without(10, 10), &undated);
        assert_eq!(changed(current(&merged.database, 10)), Some(11));
        assert_eq!(records(&merged.database), []);
    }
}

/// A group without times is in doubt and stays. So does what is in it.
#[test]
fn a_group_without_times_keeps_everything_in_it() {
    let undated = with(|own| own.group_mut(uuid(2)).unwrap().times = None);
    let merged = merged(&without(2, 10), &undated);
    let database = &merged.database;
    assert_eq!(entries_of(database, 2), uuids([20, 21]));
    assert_eq!(groups_of(database, 2), uuids([3]));
    assert_eq!(entries_of(database, 3), uuids([30]));
    assert_eq!(records(database), []);
}

/// Nobody knows whether it was changed after the deletion, also if the group
/// around it was moved before that.
#[test]
fn an_entry_without_times_in_a_group_that_was_moved_is_kept() {
    let mut deleted = database();
    delete_permanently(&mut deleted, uuid(2), at(10)).unwrap();
    let records = &mut deleted.deleted_objects.as_mut().unwrap().objects;
    let record = records.iter_mut().find(|record| record.uuid == uuid(20));
    record.unwrap().deleted = at(30).into();
    let undated = with(|own| {
        move_to(own, uuid(2), uuid(5), None, at(20)).unwrap();
        own.entry_mut(uuid(20)).unwrap().current.times = None;
    });
    let merged = merged(&deleted, &undated);
    assert_eq!(changed(current(&merged.database, 20)), Some(31));
}

/// Another program has put an object back without its time, and the record of its
/// deletion is still there. An older form of the format has no times for icons,
/// so that is usual for them.
#[test]
fn an_object_without_times_that_came_back_is_kept() {
    let undated = with(|own| {
        own.entry_mut(uuid(10)).unwrap().current.times = None;
        own.deleted_objects = without(10, 5).deleted_objects;
    });
    let merged = merged(&without(10, 10), &undated);
    assert!(merged.database.entry(uuid(10)).is_some());
    assert_eq!(records(&merged.database), []);
}

/// A record without a time says nothing.
#[test]
fn a_deletion_without_a_time_deletes_nothing() {
    let deleted = with(|own| {
        delete_permanently(own, uuid(10), at(10)).unwrap();
        own.deleted_objects.as_mut().unwrap().objects[0].deleted = Value::Absent;
    });
    let merged = merged(&deleted, &database());
    assert_eq!(changed(current(&merged.database, 10)), Some(-900));
    assert_eq!(records(&merged.database), []);
}

/// A group that another device has filled again stays with the new entry.
/// What was deleted in it stays deleted.
#[test]
fn a_group_goes_only_if_it_is_empty() {
    let mut filled = database();
    let mut version = new_entry(&filled).unwrap();
    version.uuid = uuid(99);
    add_entry(&mut filled, uuid(3), version, at(20)).unwrap();
    let merged = merged(&without(2, 10), &filled);
    let database = &merged.database;
    assert_eq!(groups_of(database, 1), uuids([2, 4, 5]));
    assert_eq!(groups_of(database, 2), uuids([3]));
    assert_eq!(entries_of(database, 3), uuids([99]));
    assert_eq!(entries_of(database, 2), []);
    let mut gone: Vec<_> = records(database)
        .into_iter()
        .map(|(uuid, _)| uuid)
        .collect();
    gone.sort_unstable();
    assert_eq!(gone, uuids([20, 21, 30]));
}

/// The same with an entry that was only moved into the group, long before it
/// was deleted: the device that deleted the group did not know the entry.
#[test]
fn an_entry_that_was_moved_into_a_deleted_group() {
    let moved = with(|own| {
        let moved = move_to(own, uuid(10), uuid(5), None, at(5));
        assert_eq!(moved, Ok(true));
    });
    let merged = merged(&without(5, 10), &moved);
    assert_eq!(entries_of(&merged.database, 5), uuids([10]));
    assert_eq!(records(&merged.database), []);
}

/// Each object is in the united list once, with the later deletion. A second
/// record with an earlier time does not bring anything back.
#[test]
fn records_are_united() {
    let record = |number, seconds| DeletedObject {
        uuid: uuid(number),
        deleted: at(seconds).into(),
        unknown: Unknown::default(),
    };
    let with_records = |records: Vec<DeletedObject>| {
        with(|own| {
            own.deleted_objects = Some(DeletedObjects {
                objects: records,
                ..DeletedObjects::default()
            });
        })
    };
    let first = with_records(vec![record(101, 1), record(102, 9), record(103, 3)]);
    let second = with_records(vec![record(102, 5), record(101, 7), record(104, 4)]);
    let merged = merged(&first, &second);
    let mut found = records(&merged.database);
    found.sort_unstable();
    let expected = [(101, 7), (102, 9), (103, 3), (104, 4)];
    assert_eq!(
        found,
        expected.map(|(number, time)| (uuid(number), Some(at(time))))
    );
    assert!(!merged.local.is_empty() && !merged.remote.is_empty());
}

/// A program that has brought an object back can have left its record. The
/// object is there, so the record means nothing.
#[test]
fn a_record_beside_its_object() {
    let both = with(|own| {
        own.deleted_objects = Some(DeletedObjects {
            objects: vec![DeletedObject {
                uuid: uuid(10),
                deleted: at(10).into(),
                unknown: Unknown::default(),
            }],
            ..DeletedObjects::default()
        });
    });
    let merged = merged(&both, &database());
    assert_eq!(changed(current(&merged.database, 10)), Some(11));
    assert_eq!(records(&merged.database), []);
    // An older deletion on the other side does not reach it either.
    let merged = self::merged(&both, &without(10, 10));
    assert!(merged.database.entry(uuid(10)).is_some());
    let merged = self::merged(&both, &without(10, 12));
    assert!(merged.database.entry(uuid(10)).is_none());
}

/// The topmost group is there whatever a record says.
#[test]
fn a_record_of_the_topmost_group() {
    let deleted = with(|own| {
        own.deleted_objects = Some(DeletedObjects {
            objects: vec![DeletedObject {
                uuid: uuid(1),
                deleted: at(10).into(),
                unknown: Unknown::default(),
            }],
            ..DeletedObjects::default()
        });
    });
    let merged = merged(&deleted, &database());
    assert_eq!(merged.database.groups().count(), 5);
}
