//! Where groups and entries are after a merge, and in which order (SYNC-17,
//! SYNC-17a, SYNC-17b).

use keemesh_core::{
    edit::{add_entry, move_to, new_entry},
    merge::{Change, Conflict, DiscardedMove, ObjectChange, ObjectKind, Side, Subject},
    model::{Database, Group, Uuid},
};

use crate::{
    checks::{merged, rename, seconds, times_mut, with},
    example::{at, database, entries_of, group, groups_of, times, uuid, uuids},
};

fn moved(object: u8, group: u8, now: i64) -> Database {
    with(|own| put(own, object, group, now))
}

fn put(database: &mut Database, object: u8, group: u8, now: i64) {
    let moved = move_to(database, uuid(object), uuid(group), None, at(now));
    assert_eq!(moved, Ok(true));
}

fn parent_of(database: &Database, object: u8) -> Uuid {
    let object = uuid(object);
    let is_parent = |group: &&Group| {
        let mut entries = group.entries.iter().map(|entry| entry.uuid());
        let mut groups = group.groups.iter().map(|group| group.uuid);
        entries.any(|uuid| uuid == object) || groups.any(|uuid| uuid == object)
    };
    database.groups().find(is_parent).unwrap().uuid
}

fn moved_at(database: &Database, object: u8) -> i64 {
    seconds(times(database, object).location_changed.get().unwrap())
}

#[test]
fn the_newer_move_counts() {
    // An entry and a group.
    for object in [10, 3] {
        let merged = merged(&moved(object, 4, 10), &moved(object, 5, 20));
        assert_eq!(parent_of(&merged.database, object), uuid(5));
        assert_eq!(moved_at(&merged.database, object), 20);
        let kind = if object == 10 {
            ObjectKind::Entry
        } else {
            ObjectKind::Group
        };
        let change = ObjectChange {
            uuid: uuid(object),
            kind,
            change: Change::Moved,
        };
        assert_eq!(merged.local.objects, [change]);
        assert!(merged.remote.is_empty());
        assert_eq!(merged.log, Default::default());
    }
}

/// Without a time for the place a move is older than every one with a time.
#[test]
fn a_move_without_a_time() {
    let undated = with(|own| {
        put(own, 10, 4, 10);
        times_mut(own, 10).location_changed = keemesh_core::model::Value::Absent;
    });
    let merged = merged(&undated, &database());
    assert_eq!(parent_of(&merged.database, 10), uuid(1));
}

/// Two moves in the same second: the object stays where it is at the target.
#[test]
fn two_moves_in_the_same_second() {
    for object in [10, 3] {
        for (local, remote) in [(4, 5), (5, 4)] {
            let merged = merged(&moved(object, local, 10), &moved(object, remote, 10));
            assert_eq!(parent_of(&merged.database, object), uuid(remote));
            assert!(merged.remote.is_empty() && merged.local.objects.len() == 1);
        }
    }
}

/// A change on one side and a move on the other one do not exclude each
/// other.
#[test]
fn a_change_and_a_move_of_the_same_group() {
    let named = with(|own| rename(own, 4, "new", 10));
    let merged = merged(&named, &moved(4, 5, 5));
    let group = merged.database.group(uuid(4)).unwrap();
    assert_eq!(group.name(), "new");
    assert_eq!(parent_of(&merged.database, 4), uuid(5));
    assert_eq!(merged.log, Default::default());
}

#[test]
fn the_newer_properties_of_a_group_count() {
    let first = with(|own| rename(own, 4, "first", 10));
    let second = with(|own| rename(own, 4, "second", 20));
    let merged = merged(&first, &second);
    let group = merged.database.group(uuid(4)).unwrap();
    assert_eq!(group.name(), "second");
    assert_eq!(group.entries.len(), 1);
    assert_eq!(merged.log, Default::default());
    assert!(merged.remote.is_empty());
}

/// A group has no history, so the log says that the local side has lost its
/// version.
#[test]
fn two_changes_of_a_group_in_the_same_second() {
    for names in [["first", "second"], ["second", "first"]] {
        let [local, remote] = names.map(|name| with(|own| rename(own, 4, name, 10)));
        let merged = merged(&local, &remote);
        assert_eq!(merged.database.group(uuid(4)).unwrap().name(), names[1]);
        let conflict = Conflict {
            subject: Subject::Group(uuid(4)),
            discarded: Side::Local,
        };
        assert_eq!(merged.log.conflicts, [conflict]);
        assert!(!merged.local.is_empty() && merged.remote.is_empty());
    }
}

/// One device moves the group 2 into 4, the other one 4 into 2. The older
/// move is discarded on both, and the group gets a time that every other
/// program follows.
#[test]
fn moves_in_a_circle() {
    for (first, second, inner, outer) in [(10, 20, 4, 2), (20, 10, 2, 4), (10, 10, 4, 2)] {
        let merged = merged(&moved(2, 4, first), &moved(4, 2, second));
        let database = &merged.database;
        assert_eq!(parent_of(database, inner), uuid(outer));
        assert_eq!(parent_of(database, outer), uuid(1));
        assert_eq!(moved_at(database, inner), first.max(second));
        assert_eq!(moved_at(database, outer), first.max(second) + 1);
        let side = if outer == 2 {
            Side::Local
        } else {
            Side::Remote
        };
        let discarded = DiscardedMove {
            group: uuid(outer),
            side,
        };
        assert_eq!(merged.log.discarded_moves, [discarded]);
        assert_eq!(database.groups().count(), 5);
        assert_eq!(database.entries().count(), 7);
    }
}

/// A group was moved on both sides in the same second, and one of these moves makes
/// a circle with another move of that second. The groups stand in the same places
/// on every device, whichever side is the target.
#[test]
fn a_circle_in_the_second_of_a_tie() {
    let one = moved(2, 4, 10);
    let mut other = moved(2, 5, 10);
    put(&mut other, 4, 2, 10);
    for (local, remote) in [(&one, &other), (&other, &one)] {
        let database = merged(local, remote).database;
        let places = [2, 4, 5].map(|group| parent_of(&database, group));
        assert_eq!(places, [5, 2, 1].map(uuid));
    }
}

/// Three groups, each one put into the next one, on two devices.
#[test]
fn a_circle_of_three_groups() {
    let first = with(|own| {
        put(own, 2, 4, 10);
        put(own, 4, 5, 20);
    });
    let merged = merged(&first, &moved(5, 2, 30));
    let database = &merged.database;
    // 5 into 2 and 4 into 5 are newer than 2 into 4.
    assert_eq!(parent_of(database, 5), uuid(2));
    assert_eq!(parent_of(database, 4), uuid(5));
    assert_eq!(parent_of(database, 2), uuid(1));
    assert_eq!(moved_at(database, 2), 31);
    assert_eq!(merged.log.discarded_moves.len(), 1);
}

/// The place on the other side is no way out either: there the group is in
/// one that is now inside it.
#[test]
fn a_group_that_fits_nowhere_goes_to_the_top() {
    let nested = with(|own| put(own, 4, 5, -500));
    // Locally 4 goes into 2 and 5 into 4. At the other device 2 goes into 5.
    let mut first = nested.clone();
    put(&mut first, 4, 2, 10);
    put(&mut first, 5, 4, 30);
    let mut second = nested;
    put(&mut second, 2, 5, 20);
    let merged = merged(&first, &second);
    let database = &merged.database;
    assert_eq!(parent_of(database, 5), uuid(4));
    assert_eq!(parent_of(database, 2), uuid(5));
    assert_eq!(parent_of(database, 4), uuid(1));
    assert_eq!(moved_at(database, 4), 31);
    assert_eq!(database.groups().count(), 5);
}

/// A chain of groups, each one in the one before it. The first one is in the
/// topmost group.
fn chain(numbers: core::ops::Range<u8>) -> Group {
    let mut inner = Vec::new();
    for number in numbers.rev() {
        inner = vec![group(number, &[], inner)];
    }
    inner.remove(0)
}

fn depth(database: &Database) -> usize {
    let mut deepest = 0;
    let mut open = vec![(&database.root, 1)];
    while let Some((group, depth)) = open.pop() {
        deepest = deepest.max(depth);
        open.extend(group.groups.iter().map(|group| (group, depth + 1)));
    }
    deepest
}

/// Two moves that are possible alone would together make the tree deeper than
/// other programs can read.
#[test]
fn moves_that_make_the_tree_too_deep() {
    let old = Database::new(group(
        1,
        &[],
        vec![chain(2..62), chain(62..122), chain(122..132)],
    ));
    // 60 levels under 60 others, and 10 more under them.
    let mut first = old.clone();
    put(&mut first, 62, 61, 10);
    let mut second = old.clone();
    put(&mut second, 122, 121, 20);
    assert_eq!((depth(&first), depth(&second)), (121, 71));
    let merged = merged(&first, &second);
    // 1 + 60 + 60 + 10 are too many. The older move is discarded.
    assert_eq!(depth(&merged.database), 71);
    assert_eq!(parent_of(&merged.database, 122), uuid(121));
    assert_eq!(parent_of(&merged.database, 62), uuid(1));
    assert_eq!(moved_at(&merged.database, 62), 11);
    assert_eq!(merged.log.discarded_moves.len(), 1);

    // One level less than the limit is possible.
    let old = Database::new(group(
        1,
        &[],
        vec![chain(2..62), chain(62..122), chain(122..128)],
    ));
    let mut first = old.clone();
    put(&mut first, 62, 61, 10);
    let mut second = old;
    put(&mut second, 122, 121, 20);
    let merged = self::merged(&first, &second);
    assert_eq!(depth(&merged.database), 127);
    assert_eq!(merged.log.discarded_moves, []);
}

/// A tree that is deeper already stays as it is.
#[test]
fn a_tree_that_is_too_deep_already() {
    let deep = Database::new(group(1, &[], vec![chain(2..200), chain(200..203)]));
    let mut other = deep.clone();
    put(&mut other, 202, 1, 10);
    let merged = merged(&deep, &other);
    assert!(merged.database == other);
    assert_eq!(depth(&merged.database), 199);
}

/// The order comes from the side on which something was moved last. What the
/// other side has in addition stands behind its neighbour.
#[test]
fn the_order_in_a_group() {
    let sorted = with(|own| {
        let moved = move_to(own, uuid(12), uuid(1), Some(0), at(10));
        assert_eq!(moved, Ok(true));
    });
    assert_eq!(entries_of(&sorted, 1), uuids([12, 10, 11]));
    let more = with(|own| {
        let mut version = new_entry(own).unwrap();
        version.uuid = uuid(99);
        add_entry(own, uuid(1), version, at(20)).unwrap();
        own.group_mut(uuid(1)).unwrap().entries.swap(2, 3);
        put(own, 5, 2, 20);
    });
    assert_eq!(entries_of(&more, 1), uuids([10, 11, 99, 12]));
    let merged = merged(&sorted, &more);
    assert_eq!(entries_of(&merged.database, 1), uuids([12, 10, 11, 99]));
    assert_eq!(groups_of(&merged.database, 1), uuids([2, 4]));
    assert_eq!(groups_of(&merged.database, 2), uuids([3, 5]));
}

/// Another order alone is no difference, but every device takes the same one.
#[test]
fn another_order_is_no_reason_to_write_a_file() {
    let other = with(|own| own.root.entries.reverse());
    let merged = merged(&database(), &other);
    assert!(merged.local.is_empty() && merged.remote.is_empty());
}

/// The state of the view belongs to the device.
#[test]
fn the_view_stays() {
    let view = |is_open: bool, number: u8| {
        with(move |own| {
            own.meta.last_selected_group = uuid(number).into();
            own.meta.last_top_visible_group = uuid(number).into();
            for number in [1, 4] {
                let group = own.group_mut(uuid(number)).unwrap();
                group.expanded = is_open.into();
                group.last_top_visible_entry = uuid(number).into();
            }
        })
    };
    let (local, remote) = (view(true, 2), view(false, 3));
    for (local, remote) in [(&local, &remote), (&remote, &local)] {
        let merged = merged(local, remote);
        assert!(merged.database == *local);
        assert!(merged.local.is_empty() && merged.remote.is_empty());
    }
}
