//! New groups and their properties.

use keemesh_core::{
    Error,
    edit::{GroupProperties, add_group, change_group},
    error::EditProblem,
    model::{Group, Inheritable, Time, Times, Uuid, Value},
};

use crate::example::{
    at, database, group, groups_of, known, old_times, problem, times, uuid, uuids,
    with_repeated_identifier,
};

fn named(name: &str) -> GroupProperties {
    GroupProperties {
        name: name.into(),
        ..GroupProperties::default()
    }
}

#[test]
fn a_new_group_is_new_in_every_respect() {
    let mut database = database();
    let before = database.clone();
    let added = add_group(&mut database, uuid(2), &named("new"), at(0)).unwrap();
    assert!(!added.is_zero());
    let groups = groups_of(&database, 2);
    assert_eq!(groups, [uuid(3), added]);
    let expected = Group {
        name: Some("new".into()),
        notes: Some("".into()),
        icon: 48.into(),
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
        expanded: true.into(),
        default_auto_type_sequence: Some("".into()),
        auto_type_enabled: Inheritable::Inherit.into(),
        searching_enabled: Inheritable::Inherit.into(),
        last_top_visible_entry: Uuid::ZERO.into(),
        ..Group::with_uuid(added)
    };
    assert_eq!(*database.group(added).unwrap(), expected);
    database.group_mut(uuid(2)).unwrap().groups.pop();
    assert!(database == before, "nothing else has changed");
}

fn all_properties() -> GroupProperties {
    GroupProperties {
        name: "name".into(),
        notes: "notes".into(),
        icon: 7,
        custom_icon: None,
        expires: true,
        expiry: Some(at(9000)),
        default_auto_type_sequence: "{TITLE}".into(),
        auto_type_enabled: Inheritable::No,
        searching_enabled: Inheritable::Yes,
        tags: vec!["a.b".into(), "c".into()],
    }
}

#[test]
fn a_new_group_gets_the_properties() {
    let mut database = database();
    let mut properties = all_properties();
    properties.tags = vec!["c".into(), "a;b".into(), "c".into()];
    let added = add_group(&mut database, uuid(1), &properties, at(0)).unwrap();
    let group = database.group(added).unwrap();
    assert_eq!(GroupProperties::of(group).unwrap(), all_properties());
    assert_eq!(group.tags, Some("a.b;c".into()));
}

/// What the user changes, and what is different in the group then.
type Case = (fn(&mut GroupProperties), fn(&mut Group));

/// Each property alone is a change, and it changes nothing else.
#[test]
fn every_property_can_be_changed() {
    let changes: [Case; 10] = [
        (|p| p.name = "new".into(), |g| g.name = Some("new".into())),
        (|p| p.notes = "new".into(), |g| g.notes = Some("new".into())),
        (|p| p.icon = 5, |g| g.icon = 5.into()),
        (
            |p| p.expires = true,
            |g| g.times.as_mut().unwrap().expires = true.into(),
        ),
        (
            |p| p.expiry = Some(at(1)),
            |g| g.times.as_mut().unwrap().expiry = at(1).into(),
        ),
        (
            |p| p.expiry = None,
            |g| g.times.as_mut().unwrap().expiry = Value::Absent,
        ),
        (
            |p| p.default_auto_type_sequence = "new".into(),
            |g| g.default_auto_type_sequence = Some("new".into()),
        ),
        (
            |p| p.auto_type_enabled = Inheritable::No,
            |g| g.auto_type_enabled = Inheritable::No.into(),
        ),
        (
            |p| p.searching_enabled = Inheritable::No,
            |g| g.searching_enabled = Inheritable::No.into(),
        ),
        (
            |p| p.tags = vec!["b".into(), "a".into()],
            |g| g.tags = Some("a;b".into()),
        ),
    ];
    for (change, expected) in changes {
        let mut database = database();
        let before = database.clone();
        let mut properties = GroupProperties::of(database.group(uuid(2)).unwrap()).unwrap();
        change(&mut properties);
        let changed = change_group(&mut database, uuid(2), &properties, at(0));
        assert_eq!(changed, Ok(true));
        let mut wanted = before;
        let group = wanted.group_mut(uuid(2)).unwrap();
        expected(group);
        let times = group.times.as_mut().unwrap();
        times.last_modified = at(0).into();
        times.last_accessed = at(0).into();
        times.usage_count = 4.into();
        assert!(database == wanted, "{properties:?}");
        let again = change_group(&mut database, uuid(2), &properties, at(5));
        assert_eq!(again, Ok(false));
        assert!(database == wanted);
    }
}

#[test]
fn a_group_changes_later_than_before_whatever_the_clock_says() {
    let mut database = database();
    for (name, now, expected) in [("a", 100, 100), ("b", 100, 101), ("c", -9000, 102)] {
        change_group(&mut database, uuid(1), &named(name), at(now)).unwrap();
        let found = times(&database, 1).last_modified.get();
        assert_eq!(found, Some(at(expected)));
    }
}

/// The values of the file stay in the form that the file has, as long as they
/// mean the same.
#[test]
fn the_same_properties_leave_no_trace() {
    let mut database = database();
    let group = database.group_mut(uuid(2)).unwrap();
    group.notes = None;
    group.icon = Value::Unreadable("folder".into());
    group.tags = Some(" b , a;b".into());
    group.searching_enabled = Value::Unreadable("maybe".into());
    group.expanded = false.into();
    let before = database.clone();
    let mut properties = GroupProperties::of(database.group(uuid(2)).unwrap()).unwrap();
    assert_eq!(properties.icon, 48);
    properties.tags.reverse();
    let changed = change_group(&mut database, uuid(2), &properties, at(0));
    assert_eq!(changed, Ok(false));
    assert!(database == before);

    properties.name = "new".into();
    change_group(&mut database, uuid(2), &properties, at(0)).unwrap();
    let group = database.group(uuid(2)).unwrap();
    assert_eq!(group.icon, Value::Unreadable("folder".into()));
    assert_eq!(group.tags, Some(" b , a;b".into()));
    assert_eq!(group.notes, None);
    assert_eq!(group.expanded, known(false));
}

#[test]
fn a_group_without_times_gets_only_those_of_the_change() {
    let mut database = database();
    database.group_mut(uuid(2)).unwrap().times = None;
    change_group(&mut database, uuid(2), &named("new"), at(0)).unwrap();
    let expected = Times {
        last_modified: at(0).into(),
        last_accessed: at(0).into(),
        usage_count: 1.into(),
        ..Times::default()
    };
    assert_eq!(*times(&database, 2), expected);
}

#[test]
fn groups_that_cannot_be_added_or_changed() {
    let mut database = with_repeated_identifier();
    let before = database.clone();
    for (number, expected) in [
        (9, EditProblem::UnknownObject),
        (10, EditProblem::UnknownObject),
        (21, EditProblem::RepeatedIdentifier),
    ] {
        let added = add_group(&mut database, uuid(number), &named("new"), at(0));
        assert_eq!(added, problem(expected));
        let changed = change_group(&mut database, uuid(number), &named("new"), at(0));
        assert_eq!(changed, problem(expected));
    }
    let bad: [fn(&mut GroupProperties); 4] = [
        |p| p.name = "\u{B}".into(),
        |p| p.notes = "a\0".into(),
        |p| p.default_auto_type_sequence = "\u{FFFF}".into(),
        |p| p.tags = vec!["good".into(), "\u{1}".into()],
    ];
    for change in bad {
        let mut properties = named("new");
        change(&mut properties);
        let added = add_group(&mut database, uuid(2), &properties, at(0));
        assert_eq!(added, problem(EditProblem::Characters));
        let changed = change_group(&mut database, uuid(2), &properties, at(0));
        assert_eq!(changed, problem(EditProblem::Characters));
    }
    assert!(database == before);
    // Such a text can be in a file. It does not stand in the way.
    let group = database.group_mut(uuid(2)).unwrap();
    group.name = Some("\u{B}".into());
    let mut properties = GroupProperties::of(group).unwrap();
    properties.notes = "new".into();
    let changed = change_group(&mut database, uuid(2), &properties, at(0));
    assert_eq!(changed, Ok(true));
}

/// A chain of groups, the last one with the number 200.
pub(crate) fn chain(depth: usize) -> keemesh_core::model::Database {
    let mut inner = group(200, &[], Vec::new());
    for _ in 2..depth {
        let mut outer = Group::with_uuid(Uuid::new_random().unwrap());
        outer.groups.push(inner);
        inner = outer;
    }
    let mut root = group(1, &[], vec![inner]);
    root.groups.push(group(2, &[20], Vec::new()));
    keemesh_core::model::Database::new(root)
}

/// The original does not open a file with more than 127 groups inside each
/// other.
#[test]
fn the_tree_never_gets_too_deep() {
    let mut database = chain(126);
    let last = add_group(&mut database, uuid(200), &named("127"), at(0)).unwrap();
    let before = database.clone();
    let result = add_group(&mut database, last, &named("128"), at(0));
    assert!(matches!(result, Err(Error::LimitExceeded { .. })));
    assert!(database == before);
    let written = crate::doc::write(&database);
    assert!(crate::doc::read(&written).is_ok());
}

#[test]
fn the_times_of_groups_have_an_end() {
    let mut database = database();
    let last = Time::from_seconds(315_537_897_599);
    let group = database.group_mut(uuid(4)).unwrap();
    group.times = Some(Times {
        last_modified: last.into(),
        ..old_times()
    });
    change_group(&mut database, uuid(4), &named("new"), at(0)).unwrap();
    assert_eq!(times(&database, 4).last_modified.get(), Some(last));
    assert_eq!(groups_of(&database, 1), uuids([2, 4, 5]));
}
