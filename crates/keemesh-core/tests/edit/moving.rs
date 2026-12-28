//! Another place for groups and entries (KDBX-10).

use keemesh_core::{
    Error,
    edit::{add_entry, change_entry, move_to, new_entry},
    error::EditProblem,
    model::{Database, Times, Uuid, Value},
};

use crate::{
    example::{
        at, database, entries_of, groups_of, old_times, problem, times, uuid, uuids,
        with_repeated_identifier,
    },
    groups::chain,
};

/// The times of the example after a move at the second 0.
fn moved_times() -> Times {
    Times {
        location_changed: at(0).into(),
        ..old_times()
    }
}

#[test]
fn an_entry_moves_to_another_group() {
    let mut database = database();
    let before = database.clone();
    let moved = move_to(&mut database, uuid(11), uuid(3), None, at(0));
    assert_eq!(moved, Ok(true));
    assert_eq!(entries_of(&database, 1), uuids([10, 12]));
    assert_eq!(entries_of(&database, 3), uuids([30, 11]));

    let mut expected = before.clone();
    let mut entry = expected.root.entries.remove(1);
    entry.current.times = Some(moved_times());
    entry.current.previous_parent = uuid(1).into();
    expected.group_mut(uuid(3)).unwrap().entries.push(entry);
    assert!(database == expected, "only place, time and origin");
}

#[test]
fn a_group_moves_with_everything_in_it() {
    let mut database = database();
    let before = database.clone();
    assert_eq!(
        move_to(&mut database, uuid(2), uuid(5), None, at(0)),
        Ok(true)
    );
    assert_eq!(groups_of(&database, 1), uuids([4, 5]));
    assert_eq!(groups_of(&database, 5), uuids([2]));

    let mut expected = before;
    let mut group = expected.root.groups.remove(0);
    group.times = Some(moved_times());
    group.previous_parent = uuid(1).into();
    expected.group_mut(uuid(5)).unwrap().groups.push(group);
    assert!(database == expected);
}

/// The place among the others counts as if the object had been taken out
/// first.
#[test]
fn an_object_gets_the_place_that_was_asked_for() {
    for (object, position, expected) in [
        (10, 0, [10, 11, 12]),
        (10, 1, [11, 10, 12]),
        (10, 2, [11, 12, 10]),
        (10, 3, [11, 12, 10]),
        (10, usize::MAX, [11, 12, 10]),
        (11, 0, [11, 10, 12]),
        (12, 0, [12, 10, 11]),
        (12, 1, [10, 12, 11]),
        (12, 2, [10, 11, 12]),
    ] {
        let mut database = database();
        let before = database.clone();
        let moved = move_to(&mut database, uuid(object), uuid(1), Some(position), at(0));
        assert_eq!(entries_of(&database, 1), uuids(expected));
        assert_eq!(moved, Ok(expected != [10, 11, 12]));
        if moved == Ok(false) {
            assert!(database == before, "no trace");
            continue;
        }
        // In the same group only the time says that something moved.
        assert_eq!(*times(&database, object), moved_times());
        let entry = database.entry(uuid(object)).unwrap();
        assert_eq!(entry.current.previous_parent, Value::Absent);
    }
    for (position, expected) in [
        (Some(0), [40, 20, 21]),
        (Some(1), [20, 40, 21]),
        (Some(2), [20, 21, 40]),
        (Some(9), [20, 21, 40]),
        (None, [20, 21, 40]),
    ] {
        let mut database = database();
        move_to(&mut database, uuid(40), uuid(2), position, at(0)).unwrap();
        assert_eq!(entries_of(&database, 2), uuids(expected));
    }
    for (object, position, expected) in [
        (2, 0, [2, 4, 5]),
        (2, 1, [4, 2, 5]),
        (2, 2, [4, 5, 2]),
        (5, 0, [5, 2, 4]),
    ] {
        let mut database = database();
        let moved = move_to(&mut database, uuid(object), uuid(1), Some(position), at(0));
        assert_eq!(moved, Ok(expected != [2, 4, 5]));
        assert_eq!(groups_of(&database, 1), uuids(expected));
    }
}

#[test]
fn a_move_to_where_the_object_is_leaves_no_trace() {
    let mut database = database();
    let before = database.clone();
    for (object, group) in [(10, 1), (12, 1), (30, 3), (2, 1), (3, 2)] {
        let moved = move_to(&mut database, uuid(object), uuid(group), None, at(0));
        assert_eq!(moved, Ok(false));
    }
    assert!(database == before);
}

/// The groups behind the one that moves get another place while it moves.
#[test]
fn a_group_moves_into_one_behind_it() {
    let mut database = database();
    let last = database.root.groups.pop().unwrap();
    database.group_mut(uuid(4)).unwrap().groups.push(last);
    // The way to group 5 leads through group 4, which moves up.
    assert_eq!(
        move_to(&mut database, uuid(2), uuid(5), None, at(0)),
        Ok(true)
    );
    assert_eq!(groups_of(&database, 1), uuids([4]));
    assert_eq!(groups_of(&database, 4), uuids([5]));
    assert_eq!(groups_of(&database, 5), uuids([2]));
    assert_eq!(groups_of(&database, 2), uuids([3]));
    // Back in front of it, and out of its own group.
    let moved = move_to(&mut database, uuid(3), uuid(1), Some(0), at(0));
    assert_eq!(moved, Ok(true));
    assert_eq!(
        move_to(&mut database, uuid(4), uuid(3), None, at(0)),
        Ok(true)
    );
    assert_eq!(groups_of(&database, 1), uuids([3]));
    assert_eq!(groups_of(&database, 3), uuids([4]));
    assert_eq!(entries_of(&database, 5), [Uuid::ZERO; 0]);
    let three = database.group(uuid(3)).unwrap();
    assert_eq!(three.previous_parent(), Some(uuid(2)));
}

/// A device with a clock behind the others.
#[test]
fn a_move_is_later_than_the_one_before() {
    let mut database = database();
    for (group, now, expected) in [(2, 0, 0), (4, 0, 1), (5, -9000, 2), (1, 50, 50)] {
        move_to(&mut database, uuid(10), uuid(group), None, at(now)).unwrap();
        let times = times(&database, 10);
        assert_eq!(times.location_changed.get(), Some(at(expected)));
        assert_eq!(times.last_modified, old_times().last_modified);
        assert_eq!(times.usage_count, old_times().usage_count);
    }
    // An object without times gets the one for its place.
    database.entry_mut(uuid(10)).unwrap().current.times = None;
    move_to(&mut database, uuid(10), uuid(2), None, at(0)).unwrap();
    let expected = Times {
        location_changed: at(0).into(),
        ..Times::default()
    };
    assert_eq!(*times(&database, 10), expected);
}

#[test]
fn moves_that_are_not_possible() {
    let mut database = with_repeated_identifier();
    let before = database.clone();
    for (object, group, expected) in [
        (1, 2, EditProblem::TopmostGroup),
        (1, 1, EditProblem::TopmostGroup),
        (2, 2, EditProblem::IntoItself),
        (2, 3, EditProblem::IntoItself),
        (9, 2, EditProblem::UnknownObject),
        (10, 9, EditProblem::UnknownObject),
        (10, 11, EditProblem::UnknownObject),
        (0, 1, EditProblem::UnknownObject),
        (21, 1, EditProblem::RepeatedIdentifier),
        (10, 21, EditProblem::RepeatedIdentifier),
    ] {
        for position in [None, Some(0), Some(7)] {
            let moved = move_to(&mut database, uuid(object), uuid(group), position, at(0));
            assert_eq!(moved, problem(expected), "{object} to {group}");
        }
    }
    assert!(database == before);
}

fn assert_too_deep(database: &mut Database, object: Uuid, group: Uuid) {
    let before = database.clone();
    let moved = move_to(database, object, group, None, at(0));
    assert!(
        matches!(moved, Err(Error::LimitExceeded { .. })),
        "{moved:?}"
    );
    assert!(*database == before);
}

/// The original does not open a file with more than 127 groups inside each
/// other.
#[test]
fn a_move_never_makes_the_tree_too_deep() {
    // The group 200 is the 126th, below it is room for one more.
    let mut database = chain(126);
    let two = database.group_mut(uuid(2)).unwrap();
    two.groups.push(crate::example::group(3, &[], Vec::new()));
    assert_too_deep(&mut database, uuid(2), uuid(200));
    assert_eq!(
        move_to(&mut database, uuid(3), uuid(200), None, at(0)),
        Ok(true)
    );
    assert_too_deep(&mut database, uuid(2), uuid(3));
    // Entries are no groups.
    assert_eq!(
        move_to(&mut database, uuid(20), uuid(3), None, at(0)),
        Ok(true)
    );
    let version = new_entry(&database).unwrap();
    add_entry(&mut database, uuid(3), version, at(0)).unwrap();
    // Out of the depth again.
    assert_eq!(
        move_to(&mut database, uuid(3), uuid(2), None, at(1)),
        Ok(true)
    );
    assert_too_deep(&mut database, uuid(2), uuid(200));
    let written = crate::doc::write(&database);
    assert!(crate::doc::read(&written).is_ok());
}

/// Another program can have made a deeper tree. It can be repaired: a group
/// goes up or stays as deep as it is, but never further down.
#[test]
fn a_tree_that_is_too_deep_already_can_be_made_flatter() {
    let mut database = chain(200);
    let top = database.root.groups[0].uuid;
    let inner = database.root.groups[0].groups[0].uuid;
    assert_too_deep(&mut database, top, uuid(2));
    assert_eq!(
        move_to(&mut database, inner, uuid(2), None, at(0)),
        Ok(true)
    );
    assert_eq!(
        move_to(&mut database, inner, uuid(1), None, at(1)),
        Ok(true)
    );
    assert_too_deep(&mut database, inner, uuid(2));
    let written = crate::doc::write(&database);
    assert!(crate::doc::read(&written).is_ok());
}

/// Unknown content that is nested deeply can be read at one place and not at
/// another. It counts together with the groups around it.
#[test]
fn unknown_content_is_not_moved_too_deep() {
    let nested = |levels: usize| format!("{}{}", "<x>".repeat(levels), "</x>".repeat(levels));
    // Up to 1024 elements inside each other: the file, the root, the topmost
    // group, the group, the entry, and the rest.
    let document = |levels: usize| {
        crate::doc::with_top(&format!(
            "<Group><UUID>{}</UUID></Group><Entry><UUID>{}</UUID>{}</Entry>",
            crate::doc::INNER,
            crate::doc::ENTRY,
            nested(levels)
        ))
    };
    for (levels, fits) in [(1019, true), (1020, false)] {
        let (mut database, _) = crate::doc::read(&document(levels)).unwrap();
        let (entry, group) = (
            database.root.entries[0].uuid(),
            database.root.groups[0].uuid,
        );
        if fits {
            assert_eq!(move_to(&mut database, entry, group, None, at(0)), Ok(true));
        } else {
            assert_too_deep(&mut database, entry, group);
        }
        assert!(crate::doc::read(&crate::doc::write(&database)).is_ok());
    }
    assert!(crate::doc::read(&document(1021)).is_err());
}

/// All places for unknown content in a version of an entry.
const IN_VERSION: [&str; 8] = [
    "{}",
    "<Times>{}</Times>",
    "<String><Key>k</Key><Value>v</Value>{}</String>",
    "<Binary><Key>f</Key><Value Ref=\"0\"></Value>{}</Binary>",
    "<AutoType>{}</AutoType>",
    "<AutoType><Association><Window>w</Window>{}</Association></AutoType>",
    "<CustomData>{}</CustomData>",
    "<CustomData><Item><Key>k</Key><Value>v</Value>{}</Item></CustomData>",
];

/// Content with so many elements inside each other, the last one with an
/// encrypted value or without anything.
fn nested(levels: usize, is_protected: bool) -> String {
    let (start, end) = ("<x>".repeat(levels - 1), "</x>".repeat(levels - 1));
    let last = if is_protected {
        "<x Protected=\"True\">[[v]]</x>"
    } else {
        "<x></x>"
    };
    [&start, last, &end].concat()
}

fn read(document: &str) -> Option<Database> {
    let contents = [crate::doc::content("content", false)];
    let database = crate::doc::read_with(document, &contents);
    database.ok().map(|(database, _)| database)
}

/// A change is refused exactly when the reader would refuse the file that
/// comes of it, wherever the unknown content is.
#[test]
fn the_depth_of_unknown_content_is_counted_like_the_reader_counts_it() {
    use crate::doc::{ENTRY, INNER, OTHER};
    let version = |content: &str| format!("<Entry><UUID>{ENTRY}</UUID>{content}</Entry>");
    let group = |uuid: &str, content: &str| format!("<Group><UUID>{uuid}</UUID>{content}</Group>");
    let beside = |object: &str| {
        let (entry, group_) = if object.starts_with("<Entry>") {
            (object, "")
        } else {
            ("", object)
        };
        crate::doc::with_top(&format!("{entry}{}{group_}", group(INNER, "")))
    };
    let inside = |object: &str| crate::doc::with_top(&group(INNER, object));

    // Every object with a place for the content.
    let mut objects = Vec::new();
    for place in IN_VERSION {
        let history = format!("<History>{}</History>", version(place));
        objects.extend([version(place), version(&history)]);
        objects.push(group(OTHER, &version(place)));
    }
    objects.push(version("<History>{}</History>"));
    for place in [&IN_VERSION[..2], &IN_VERSION[6..]].concat() {
        objects.push(group(OTHER, place));
        objects.push(group(OTHER, &group(crate::doc::ZERO, place)));
    }
    let (mut moved, mut refused) = (0, 0);
    for object in &objects {
        for levels in 1012..=1021 {
            let object = object.replace("{}", &nested(levels, levels % 2 == 0));
            let Some(mut database) = read(&beside(&object)) else {
                continue;
            };
            let target = database.root.groups[0].uuid;
            let own = match database.root.entries.first() {
                Some(entry) => entry.uuid(),
                None => database.root.groups[1].uuid,
            };
            let result = move_to(&mut database, own, target, None, at(0));
            assert_eq!(result.is_ok(), read(&inside(&object)).is_some());
            *if result.is_ok() {
                &mut moved
            } else {
                &mut refused
            } += 1;
        }
    }
    assert!(moved > objects.len() && refused >= objects.len());

    // A change puts the version before into the history.
    for place in IN_VERSION {
        for levels in 1012..=1021 {
            let content = place.replace("{}", &nested(levels, levels % 2 == 0));
            let Some(mut database) = read(&crate::doc::with_top(&version(&content))) else {
                continue;
            };
            let mut new = database.root.entries[0].current.clone();
            new.set_field("Title", "new".into(), false);
            let result = change_entry(&mut database, new.uuid, new, at(0));
            let history = format!("<History>{}</History>", version(&content));
            let after = version(&format!("{content}{history}"));
            assert_eq!(
                result.is_ok(),
                read(&crate::doc::with_top(&after)).is_some()
            );
        }
    }
}
