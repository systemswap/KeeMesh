//! Deleting: into the recycle bin and for good (KDBX-10).

use keemesh_core::{
    edit::{
        Deletion, PermanentReason, change_group, delete, delete_permanently, empty_recycle_bin,
        move_to, recycle_bin, set_recycle_bin_enabled,
    },
    error::EditProblem,
    model::{
        CustomIcon, CustomIcons, Database, DeletedObject, DeletedObjects, Group, Inheritable, Time,
        Times, Unknown, Uuid, Value,
    },
};

use crate::{
    example::{
        at, database, entries_of, group, groups_of, old_times, problem, records, times, uuid,
        uuids, with_repeated_identifier,
    },
    groups::chain,
};

/// The name for a new recycle bin.
const NAME: &str = "Bin";

/// The example with the group 5 as the recycle bin.
fn with_bin() -> Database {
    let mut database = database();
    database.meta.recycle_bin = uuid(5).into();
    database
}

fn recycle(database: &mut Database, number: u8, now: i64) {
    let deleted = delete(database, uuid(number), NAME, at(now));
    assert_eq!(deleted, Ok(Deletion::Recycled));
}

#[test]
fn a_deleted_entry_goes_to_the_recycle_bin() {
    let mut database = with_bin();
    let mut expected = database.clone();
    recycle(&mut database, 11, 0);
    // Exactly what a move does.
    move_to(&mut expected, uuid(11), uuid(5), None, at(0)).unwrap();
    assert!(database == expected);
    assert_eq!(entries_of(&database, 5), uuids([11]));
    assert_eq!(records(&database), []);
    recycle(&mut database, 2, 0);
    assert_eq!(groups_of(&database, 5), uuids([2]));
    assert_eq!(groups_of(&database, 2), uuids([3]), "with all it has");
}

/// A deletion can be undone: the object knows where it was.
#[test]
fn a_deletion_can_be_undone() {
    let mut database = with_bin();
    let before = database.clone();
    recycle(&mut database, 21, 0);
    let version = crate::example::current(&database, 21);
    let origin = version.previous_parent().unwrap();
    assert_eq!(origin, uuid(2));
    move_to(&mut database, uuid(21), origin, None, at(0)).unwrap();
    assert_eq!(entries_of(&database, 2), uuids([20, 21]));
    let version = &mut database.entry_mut(uuid(21)).unwrap().current;
    assert_eq!(version.previous_parent(), Some(uuid(5)));
    let times = version.times.as_mut().unwrap();
    assert_eq!(times.location_changed, at(1).into());
    times.location_changed = old_times().location_changed;
    version.previous_parent = Value::Absent;
    assert!(database == before);
}

/// The database names no group, one that is not there, or the topmost one.
#[test]
fn a_missing_recycle_bin_is_created() {
    let named = [
        Value::Absent,
        Uuid::ZERO.into(),
        uuid(99).into(),
        uuid(10).into(),
        uuid(1).into(),
        Value::Unreadable("bin".into()),
    ];
    for name in named {
        let mut database = database();
        database.meta.recycle_bin = name;
        database.meta.recycle_bin_changed = at(-500).into();
        assert_eq!(recycle_bin(&database), None);
        recycle(&mut database, 2, 0);
        let bin = recycle_bin(&database).unwrap().clone();
        let expected = Group {
            name: Some(NAME.into()),
            notes: Some("".into()),
            icon: 43.into(),
            times: Some(Times {
                created: at(0).into(),
                last_modified: at(0).into(),
                last_accessed: at(0).into(),
                expiry: at(0).into(),
                expires: false.into(),
                usage_count: 0.into(),
                location_changed: at(0).into(),
                ..Times::default()
            }),
            expanded: false.into(),
            default_auto_type_sequence: Some("".into()),
            auto_type_enabled: Inheritable::No.into(),
            searching_enabled: Inheritable::No.into(),
            last_top_visible_entry: Uuid::ZERO.into(),
            groups: bin.groups.clone(),
            ..Group::with_uuid(bin.uuid)
        };
        assert_eq!(bin, expected);
        assert_eq!(bin.groups[0].uuid, uuid(2));
        let groups: Vec<Uuid> = database.root.groups.iter().map(|g| g.uuid).collect();
        assert_eq!(groups, [uuid(4), uuid(5), bin.uuid]);
        assert_eq!(database.meta.recycle_bin, bin.uuid.into());
        // Two devices can both create one. The later choice is used.
        assert_eq!(database.meta.recycle_bin_changed, at(0).into());

        // From now on there is one.
        recycle(&mut database, 10, 5);
        assert_eq!(database.root.groups.len(), 3);
        assert_eq!(database.meta.recycle_bin_changed, at(0).into());
        assert_eq!(recycle_bin(&database).unwrap().entries.len(), 1);
    }
}

#[test]
fn the_choice_of_a_new_recycle_bin_is_later_than_the_one_before() {
    let mut database = database();
    database.meta.recycle_bin_changed = at(100).into();
    recycle(&mut database, 10, 0);
    assert_eq!(database.meta.recycle_bin_changed, at(101).into());
}

/// Nothing is deleted for good without asking.
#[test]
fn what_cannot_be_recycled_needs_a_confirmation() {
    let mut switched_off = with_bin();
    set_recycle_bin_enabled(&mut switched_off, false, at(0));
    let mut inner_bin = database();
    inner_bin.meta.recycle_bin = uuid(3).into();
    let check = |database: &mut Database, object, reason| {
        let before = database.clone();
        let deleted = delete(database, object, NAME, at(0));
        assert_eq!(deleted, Ok(Deletion::WouldBePermanent(reason)));
        assert!(*database == before, "{reason:?}");
    };
    check(&mut switched_off, uuid(10), PermanentReason::RecycleBinOff);
    check(&mut switched_off, uuid(2), PermanentReason::RecycleBinOff);
    check(&mut inner_bin, uuid(30), PermanentReason::InRecycleBin);
    check(&mut inner_bin, uuid(3), PermanentReason::IsRecycleBin);
    check(&mut inner_bin, uuid(2), PermanentReason::ContainsRecycleBin);
    // One more level around 126 groups inside each other.
    for named in [Value::Absent, uuid(2).into()] {
        let mut deep = chain(127);
        deep.meta.recycle_bin = named;
        let object = deep.root.groups[0].uuid;
        check(&mut deep, object, PermanentReason::TooDeep);
    }
    // Beside a group with the recycle bin and one level less deep it works.
    recycle(&mut inner_bin, 20, 0);
    recycle(&mut inner_bin, 5, 0);
    let mut deep = chain(126);
    let top = deep.root.groups[0].uuid;
    assert_eq!(delete(&mut deep, top, NAME, at(0)), Ok(Deletion::Recycled));
    assert!(crate::doc::read(&crate::doc::write(&deep)).is_ok());
}

/// The records of the objects, by identifier.
fn sorted_records(database: &Database) -> Vec<(Uuid, Option<Time>)> {
    let mut records = records(database);
    records.sort();
    records
}

#[test]
fn a_permanent_deletion_leaves_records_for_all_that_is_gone() {
    let mut database = database();
    let before = database.clone();
    assert_eq!(delete_permanently(&mut database, uuid(2), at(0)), Ok(()));
    let gone = [2, 3, 20, 21, 30].map(|number| (uuid(number), Some(at(0))));
    assert_eq!(sorted_records(&database), gone);
    assert_eq!(delete_permanently(&mut database, uuid(10), at(7)), Ok(()));
    let all = records(&database);
    assert_eq!(all.len(), 6);
    assert_eq!(all[5], (uuid(10), Some(at(7))), "behind the others");

    let mut expected = before;
    expected.root.groups.remove(0);
    expected.root.entries.remove(0);
    expected.deleted_objects = database.deleted_objects.clone();
    assert!(database == expected, "nothing else");
}

/// A merge only deletes what has not changed since. So the record has to be
/// later than the last change and the last move, whatever the clock says.
#[test]
fn a_record_is_later_than_the_last_change_of_its_object() {
    let mut database = database();
    let set = |times: &mut Option<Times>, changed: i64, moved: i64| {
        let times = times.as_mut().unwrap();
        times.last_modified = at(changed).into();
        times.location_changed = at(moved).into();
    };
    set(&mut database.group_mut(uuid(2)).unwrap().times, 500, 0);
    set(&mut database.group_mut(uuid(3)).unwrap().times, 0, 600);
    let mut entry = |number, changed, moved| {
        let entry = database.entry_mut(uuid(number)).unwrap();
        set(&mut entry.current.times, changed, moved);
    };
    entry(20, 700, -700);
    entry(21, 800, 801);
    entry(30, 99, 98);
    delete_permanently(&mut database, uuid(2), at(100)).unwrap();
    let expected = [(2, 501), (3, 601), (20, 701), (21, 802), (30, 100)]
        .map(|(number, time)| (uuid(number), Some(at(time))));
    assert_eq!(sorted_records(&database), expected);
    // The time of an entry in the recycle bin is that of the move there.
    let mut database = with_bin();
    recycle(&mut database, 10, 100);
    delete_permanently(&mut database, uuid(10), at(100)).unwrap();
    assert_eq!(records(&database), [(uuid(10), Some(at(101)))]);
}

/// An object can have come back in a merge.
#[test]
fn there_is_never_a_second_record() {
    let record = |number, time: Value<Time>| DeletedObject {
        uuid: uuid(number),
        deleted: time,
        unknown: Unknown::default(),
    };
    let mut database = database();
    database.deleted_objects = Some(DeletedObjects {
        objects: vec![
            record(20, at(-5).into()),
            record(99, at(-5).into()),
            record(21, at(5000).into()),
            record(3, Value::Absent),
            record(2, Value::Unreadable("soon".into())),
        ],
        ..DeletedObjects::default()
    });
    delete_permanently(&mut database, uuid(2), at(0)).unwrap();
    let expected = [(20, 0), (99, -5), (21, 5000), (3, 0), (2, 0), (30, 0)];
    let expected = expected.map(|(number, time)| (uuid(number), Some(at(time))));
    assert_eq!(records(&database), expected);
}

#[test]
fn emptying_the_recycle_bin_keeps_the_recycle_bin() {
    let mut database = with_bin();
    assert_eq!(empty_recycle_bin(&mut database, at(0)), Ok(0));
    assert_eq!(database.deleted_objects, None, "nothing was deleted");
    recycle(&mut database, 2, 0);
    recycle(&mut database, 10, 0);
    let before = database.clone();
    assert_eq!(empty_recycle_bin(&mut database, at(50)), Ok(6));
    assert_eq!(groups_of(&database, 1), uuids([4, 5]));
    let gone = [2, 3, 10, 20, 21, 30].map(|number| (uuid(number), Some(at(50))));
    assert_eq!(sorted_records(&database), gone);
    let mut expected = before;
    let bin = expected.group_mut(uuid(5)).unwrap();
    bin.groups.clear();
    bin.entries.clear();
    expected.deleted_objects = database.deleted_objects.clone();
    assert!(database == expected);

    // Without a recycle bin nothing is deleted, least of all everything.
    for name in [Value::Absent, uuid(1).into(), uuid(77).into()] {
        let mut database = crate::example::database();
        database.meta.recycle_bin = name;
        let before = database.clone();
        assert_eq!(empty_recycle_bin(&mut database, at(0)), Ok(0));
        assert!(database == before);
    }
}

/// Switching the recycle bin off is no reason to keep what is in it.
#[test]
fn a_recycle_bin_that_is_switched_off_can_be_emptied() {
    let mut database = with_bin();
    recycle(&mut database, 10, 0);
    set_recycle_bin_enabled(&mut database, false, at(0));
    assert_eq!(empty_recycle_bin(&mut database, at(0)), Ok(1));
}

/// A reference to something that is gone means none. Taking it out would be a
/// change of its own.
#[test]
fn references_to_a_deleted_group_stay() {
    let mut database = with_bin();
    recycle(&mut database, 10, 0);
    database.meta.entry_templates_group = uuid(5).into();
    database.meta.last_selected_group = uuid(5).into();
    database.meta.last_top_visible_group = uuid(5).into();
    database.root.last_top_visible_entry = uuid(10).into();
    move_to(&mut database, uuid(10), uuid(4), None, at(0)).unwrap();
    let before = database.clone();
    delete_permanently(&mut database, uuid(5), at(9)).unwrap();
    assert!(database.meta == before.meta);
    let version = crate::example::current(&database, 10);
    assert_eq!(version.previous_parent(), Some(uuid(5)));
    assert_eq!(recycle_bin(&database), None);
    delete_permanently(&mut database, uuid(10), at(9)).unwrap();
    assert_eq!(database.root.last_top_visible_entry, uuid(10).into());
    // The next deletion creates a new recycle bin.
    recycle(&mut database, 11, 0);
    assert_ne!(recycle_bin(&database).unwrap().uuid, uuid(5));
}

#[test]
fn deletions_that_are_not_possible() {
    let mut database = with_repeated_identifier();
    database.meta.recycle_bin = uuid(5).into();
    // An icon with the identifier of an entry.
    database.meta.custom_icons = Some(CustomIcons {
        icons: vec![CustomIcon {
            uuid: Some(uuid(12)),
            ..CustomIcon::default()
        }],
        ..CustomIcons::default()
    });
    let before = database.clone();
    for (number, expected) in [
        (1, EditProblem::TopmostGroup),
        (9, EditProblem::UnknownObject),
        (0, EditProblem::UnknownObject),
        (21, EditProblem::RepeatedIdentifier),
    ] {
        let deleted = delete(&mut database, uuid(number), NAME, at(0));
        assert_eq!(deleted, problem(expected));
        let deleted = delete_permanently(&mut database, uuid(number), at(0));
        assert_eq!(deleted, problem(expected));
    }
    // One of the twins is in this group, the other one is not. The record
    // would delete both in the next merge.
    for number in [2, 4, 12] {
        let deleted = delete_permanently(&mut database, uuid(number), at(0));
        assert_eq!(deleted, problem(EditProblem::RepeatedIdentifier));
    }
    database.meta.recycle_bin = uuid(2).into();
    let emptied = empty_recycle_bin(&mut database, at(0));
    assert_eq!(emptied, problem(EditProblem::RepeatedIdentifier));
    database.meta.recycle_bin = uuid(5).into();
    assert!(database == before);
    // Into the recycle bin both can go.
    recycle(&mut database, 2, 0);
    recycle(&mut database, 4, 0);
    // Both at once is no danger for anything that stays.
    assert_eq!(empty_recycle_bin(&mut database, at(0)), Ok(7));
    let mut found = records(&database);
    found.dedup();
    assert_eq!(found.len(), 6, "one record for both");

    let mut database = crate::example::database();
    let before = database.clone();
    let deleted = delete(&mut database, uuid(10), "\u{B}", at(0));
    assert_eq!(deleted, problem(EditProblem::Characters));
    assert!(database == before);
}

/// Two groups with the identifier that the database names: nobody can say
/// which of them is the recycle bin.
#[test]
fn a_repeated_recycle_bin_is_not_guessed() {
    let mut database = with_bin();
    database.root.groups.push(group(5, &[50], Vec::new()));
    let before = database.clone();
    let twice = problem(EditProblem::RepeatedIdentifier);
    assert_eq!(delete(&mut database, uuid(10), NAME, at(0)), twice);
    let twice = problem(EditProblem::RepeatedIdentifier);
    assert_eq!(empty_recycle_bin(&mut database, at(0)), twice);
    assert!(database == before);
}

/// The recycle bin is a group like any other.
#[test]
fn the_recycle_bin_can_be_changed_and_moved() {
    let mut database = with_bin();
    recycle(&mut database, 10, 0);
    let mut properties =
        keemesh_core::edit::GroupProperties::of(database.group(uuid(5)).unwrap()).unwrap();
    properties.name = "Old things".into();
    assert_eq!(
        change_group(&mut database, uuid(5), &properties, at(1)),
        Ok(true)
    );
    assert_eq!(
        move_to(&mut database, uuid(5), uuid(3), None, at(1)),
        Ok(true)
    );
    assert_eq!(recycle_bin(&database).unwrap().uuid, uuid(5));
    recycle(&mut database, 11, 2);
    assert_eq!(entries_of(&database, 5), uuids([10, 11]));
    assert_eq!(times(&database, 11).location_changed, at(2).into());
}
