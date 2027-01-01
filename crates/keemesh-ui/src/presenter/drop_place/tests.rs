use keemesh_core::{model::Time, secret::SharedText};

use super::*;
use crate::presenter::tree::{
    self,
    tests::{NONE_EXPIRED, database, group, id, numbers, rows_in, rows_of},
};

/// Upper edge, middle and lower edge of a row.
const UPPER: f32 = 0.1;
const MIDDLE: f32 = 0.4;
const LOWER: f32 = 0.9;
/// Farther to the right than any row.
const RIGHT: usize = 9;

/// The group, the position in it, and the line with its gap and its level.
type Place = (u8, Option<usize>, Option<(usize, usize)>);

/// Where `object` falls from this place over the rows, with these groups open.
fn fall(
    database: &Database,
    open: &[u8],
    object: u8,
    (row, part, level): (usize, f32, usize),
) -> Option<Place> {
    let rows = rows_of(database, open, NONE_EXPIRED);
    let pointer = Pointer { row, part, level };
    let place = drop_place(&rows, database, TreeOrder::Own, true, id(object), pointer)?;
    // The row that is highlighted is that of the group.
    assert_eq!(rows[place.row].uuid, place.group);
    let line = place.line.map(|line| (line.gap, line.level));
    Some((place.group.as_bytes()[0], place.position, line))
}

/// The rows are 1, 2, 3, 30, 4, 5, 10. The groups 3 and 4 are in 2, which is
/// in 1 as 5 is.
fn small(object: u8, pointer: (usize, f32, usize)) -> Option<Place> {
    fall(&database(), &[1, 2, 3], object, pointer)
}

#[test]
fn the_middle_of_a_group_leads_into_it() {
    assert_eq!(small(30, (5, MIDDLE, 0)), Some((5, None, None)));
    assert_eq!(small(30, (5, 0.7, 0)), Some((5, None, None)));
    assert_eq!(small(3, (5, MIDDLE, RIGHT)), Some((5, None, None)));
    // Also if it is open.
    assert_eq!(small(10, (2, MIDDLE, 0)), Some((3, None, None)));
}

#[test]
fn between_two_groups_is_the_group_around_them() {
    // Below 4 and above 5 on the topmost level, and between 3 and 4. An entry
    // comes behind the groups and the other entries.
    let last = Some(1);
    assert_eq!(small(30, (5, UPPER, RIGHT)), Some((1, last, Some((7, 1)))));
    assert_eq!(small(30, (4, UPPER, 0)), Some((2, Some(0), Some((5, 2)))));
    let closed = |pointer| fall(&database(), &[1], 50, pointer);
    // The rows are 1, 2, 5, 10.
    assert_eq!(closed((1, LOWER, RIGHT)), Some((1, last, Some((4, 1)))));
    assert_eq!(closed((2, UPPER, RIGHT)), Some((1, last, Some((4, 1)))));
    // Behind the last group is before the first entry.
    assert_eq!(small(30, (5, LOWER, 0)), Some((1, Some(0), Some((6, 1)))));
    // The only entry is the last one already.
    assert_eq!(small(10, (5, UPPER, RIGHT)), None);
}

#[test]
fn beside_an_entry_is_the_group_in_which_it_is() {
    // The line is at the gap that is nearer.
    assert_eq!(small(10, (3, UPPER, 0)), Some((3, Some(0), Some((3, 3)))));
    assert_eq!(small(10, (3, MIDDLE, 0)), Some((3, Some(0), Some((3, 3)))));
    assert_eq!(small(10, (3, 0.6, 0)), Some((3, Some(1), Some((4, 3)))));
    assert_eq!(small(30, (6, MIDDLE, 0)), Some((1, Some(0), Some((6, 1)))));
    // For a group this is behind the other groups, before all entries.
    assert_eq!(small(5, (3, MIDDLE, 0)), Some((3, Some(0), Some((3, 3)))));
    assert_eq!(small(5, (3, 0.6, 0)), Some((3, Some(0), Some((3, 3)))));
    assert_eq!(small(3, (6, MIDDLE, 0)), Some((1, Some(2), Some((6, 1)))));
    assert_eq!(small(3, (6, 0.6, 0)), Some((1, Some(2), Some((6, 1)))));
}

#[test]
fn below_the_last_row_is_the_topmost_group() {
    let end = Some((1, Some(1), Some((7, 1))));
    assert_eq!(small(30, (7, MIDDLE, RIGHT)), end);
    let far = Some((1, Some(2), Some((6, 1))));
    assert_eq!(small(3, (99, UPPER, 0)), far);
    // Without a gap in it, the topmost group itself.
    let closed = fall(&database(), &[], 30, (5, MIDDLE, 0));
    assert_eq!(closed, Some((1, None, None)));
    assert_eq!(fall(&database(), &[], 30, (0, LOWER, 0)), closed);
}

#[test]
fn the_lower_edge_of_an_open_group_is_its_beginning() {
    assert_eq!(small(5, (1, LOWER, 0)), Some((2, Some(0), Some((2, 2)))));
    assert_eq!(small(4, (0, LOWER, 0)), Some((1, Some(0), Some((1, 1)))));
    // For an entry behind the groups.
    assert_eq!(small(10, (1, LOWER, 0)), Some((2, Some(0), Some((5, 2)))));
}

#[test]
fn nothing_goes_above_the_topmost_group() {
    assert_eq!(small(30, (0, UPPER, 0)), Some((1, None, None)));
    assert_eq!(small(3, (0, UPPER, 0)), Some((1, None, None)));
}

/// The rows are 1, 2, 3, 4, 5.
#[test]
fn without_entries_in_the_tree_an_entry_falls_only_into_a_group() {
    let database = database();
    let rows = rows_of(&database, &[1, 2], tree::Members::Groups);
    let fall = |object, (row, part, level)| {
        let pointer = Pointer { row, part, level };
        let order = TreeOrder::Own;
        let place = drop_place(&rows, &database, order, false, id(object), pointer)?;
        let line = place.line.map(|line| (line.gap, line.level));
        Some((place.group.as_bytes()[0], place.position, line))
    };
    for part in [UPPER, MIDDLE, LOWER] {
        assert_eq!(fall(30, (4, part, RIGHT)), Some((5, None, None)));
        assert_eq!(fall(30, (1, part, 0)), Some((2, None, None)));
        // It is there already.
        assert_eq!(fall(30, (2, part, 0)), None);
    }
    assert_eq!(fall(30, (9, UPPER, 0)), Some((1, None, None)));
    assert_eq!(fall(10, (9, UPPER, 0)), None);
    // A group still has a place among the others.
    assert_eq!(fall(5, (1, UPPER, 0)), Some((1, Some(0), Some((1, 1)))));
    assert_eq!(fall(3, (4, MIDDLE, 0)), Some((5, None, None)));
}

fn deep_database() -> Database {
    let innermost = group(4, vec![], &[(40, "d")]);
    let outer = group(2, vec![group(3, vec![innermost], &[])], &[]);
    Database::new(group(1, vec![outer, group(5, vec![], &[(50, "e")])], &[]))
}

/// The rows are 1, 2, 3, 4, 40, 5: at the end of the entry 40 three groups end
/// at once.
fn deep(object: u8, pointer: (usize, f32, usize)) -> Option<Place> {
    fall(&deep_database(), &[1, 2, 3, 4], object, pointer)
}

#[test]
fn where_several_groups_end_the_mouse_chooses_the_level() {
    let place = |level| deep(50, (4, LOWER, level));
    assert_eq!(place(RIGHT), Some((4, Some(1), Some((5, 4)))));
    assert_eq!(place(4), Some((4, Some(1), Some((5, 4)))));
    assert_eq!(place(3), Some((3, Some(0), Some((5, 3)))));
    assert_eq!(place(2), Some((2, Some(0), Some((5, 2)))));
    // Behind the group 5.
    assert_eq!(place(1), Some((1, Some(0), Some((6, 1)))));
    assert_eq!(place(0), Some((1, Some(0), Some((6, 1)))));
    // The group comes behind the one that ends there.
    let place = |level| deep(5, (4, LOWER, level));
    assert_eq!(place(4), Some((4, Some(0), Some((4, 4)))));
    assert_eq!(place(3), Some((3, Some(1), Some((5, 3)))));
    assert_eq!(place(2), Some((2, Some(1), Some((5, 2)))));
    // There it is already.
    assert_eq!(place(1), None);
    // Only the lower edge is so.
    assert_eq!(deep(50, (4, 0.7, 1)), Some((4, Some(1), Some((5, 4)))));
}

#[test]
fn at_the_end_of_the_tree_the_mouse_chooses_too() {
    let innermost = group(3, vec![], &[(30, "c")]);
    let outer = vec![group(4, vec![], &[]), group(2, vec![innermost], &[])];
    let database = Database::new(group(1, outer, &[]));
    // The rows are 1, 4, 2, 3, 30.
    let place = |level| fall(&database, &[1, 2, 3], 4, (4, LOWER, level));
    assert_eq!(place(1), Some((1, Some(1), Some((5, 1)))));
    assert_eq!(place(2), Some((2, Some(1), Some((5, 2)))));
    assert_eq!(place(3), Some((3, Some(0), Some((4, 3)))));
}

#[test]
fn the_level_is_not_deeper_than_what_goes_on_below() {
    // 4 comes after 30 in the same group as 3.
    assert_eq!(small(10, (3, LOWER, 0)), Some((2, Some(0), Some((5, 2)))));
    assert_eq!(small(10, (3, LOWER, 3)), Some((3, Some(1), Some((4, 3)))));
}

#[test]
fn the_line_decides_the_order_of_groups() {
    let numbers = 2..=5;
    let groups = numbers.map(|number| group(number, vec![], &[])).collect();
    let database = Database::new(group(1, groups, &[]));
    // The rows are 1, 2, 3, 4, 5.
    let place = |object, row, part| {
        let place = fall(&database, &[1], object, (row, part, 1))?;
        assert_eq!(place.0, 1);
        place.1
    };
    assert_eq!(place(2, 4, UPPER), Some(2));
    assert_eq!(place(2, 4, LOWER), Some(3));
    assert_eq!(place(2, 9, UPPER), Some(3));
    assert_eq!(place(5, 1, UPPER), Some(0));
    assert_eq!(place(5, 0, LOWER), Some(0));
    assert_eq!(place(5, 2, LOWER), Some(2));
    // Both sides of the group itself are the place where it is.
    for (row, part) in [(2, UPPER), (2, LOWER), (1, LOWER), (3, UPPER)] {
        assert_eq!(fall(&database, &[1], 3, (row, part, 1)), None);
    }
    assert_eq!(fall(&database, &[1], 5, (9, UPPER, 1)), None);
}

#[test]
fn nothing_falls_where_it_is_or_where_it_cannot_be() {
    // Into its group again, on the group and beside its neighbours.
    assert_eq!(small(30, (2, MIDDLE, 0)), None);
    assert_eq!(small(30, (2, LOWER, 0)), None);
    assert_eq!(small(30, (3, MIDDLE, 0)), None);
    assert_eq!(small(10, (5, UPPER, 0)), None);
    assert_eq!(small(3, (1, MIDDLE, 0)), None);
    // A group into itself and into a group in it.
    assert_eq!(small(2, (1, MIDDLE, 0)), None);
    assert_eq!(small(2, (1, LOWER, 0)), None);
    assert_eq!(small(2, (2, MIDDLE, 0)), None);
    assert_eq!(small(2, (2, UPPER, 0)), None);
    assert_eq!(small(2, (3, MIDDLE, 0)), None);
    // The topmost group, and what is no longer there.
    for part in [UPPER, MIDDLE, LOWER] {
        for row in 0..8 {
            assert_eq!(small(1, (row, part, 1)), None);
            assert_eq!(small(9, (row, part, 1)), None);
        }
    }
}

/// 1 ( 2, 3, 4 ) with entries in all of them, where 4 is the recycle bin. The
/// names are in no order.
fn with_recycle_bin() -> Database {
    let groups = vec![
        group(
            2,
            vec![group(20, vec![], &[])],
            &[(21, "Lima"), (22, "echo"), (23, "Zulu")],
        ),
        group(3, vec![], &[(31, "Papa"), (32, "Alpha")]),
        group(
            4,
            vec![group(40, vec![], &[(43, "Oscar"), (44, "Bravo")])],
            &[(41, "Tango"), (42, "Delta")],
        ),
    ];
    let entries = [(11, "Yankee"), (12, "Lima"), (13, "Charlie")];
    let mut database = Database::new(group(1, groups, &entries));
    let names = [
        (1, "Top"),
        (2, "Mike"),
        (3, "Golf"),
        (4, "Bin"),
        (20, "Hotel"),
        (40, "Old"),
    ];
    let groups = &mut database.root;
    for (number, name) in names {
        let mut open = vec![&mut *groups];
        while let Some(group) = open.pop() {
            if group.uuid == id(number) {
                group.name = Some(SharedText::copy_of(name).unwrap());
            }
            open.extend(group.groups.iter_mut());
        }
    }
    database.meta.recycle_bin = id(4).into();
    database
}

/// Lets everything go at every place, and looks where its row is then: exactly
/// at the line, or in the group that was highlighted.
#[test]
fn everything_comes_to_the_place_of_the_line() {
    let mut count = 0;
    for database in [database(), deep_database(), with_recycle_bin()] {
        for open in [&[1, 2, 3, 4, 5, 20, 40][..], &[1, 2, 3], &[1, 4]] {
            for order in [TreeOrder::Own, TreeOrder::ByTitle] {
                let rows = rows_in(&database, open, NONE_EXPIRED, order);
                for (own, row) in rows.iter().enumerate() {
                    count += drop_everywhere(&database, open, order, &rows, (own, row));
                }
            }
        }
    }
    assert!(count > 1_000, "{count}");
}

fn drop_everywhere(
    database: &Database,
    open: &[u8],
    order: TreeOrder,
    rows: &[TreeRow],
    (own, object): (usize, &TreeRow),
) -> usize {
    let inside = rows.iter().skip(own + 1);
    let inside = inside
        .take_while(|other| other.level > object.level)
        .count();
    let mut count = 0;
    let parts = [UPPER, MIDDLE, 0.6, LOWER];
    let places = (0..=rows.len()).flat_map(|row| parts.map(|part| (row, part)));
    for ((row, part), level) in places.flat_map(|place| (0..5).map(move |level| (place, level))) {
        let pointer = Pointer { row, part, level };
        let Some(place) = drop_place(rows, database, order, true, object.uuid, pointer) else {
            continue;
        };
        let mut changed = database.clone();
        let is_moved = edit::move_to(
            &mut changed,
            object.uuid,
            place.group,
            place.position,
            Time::now(),
        );
        // Where it is already, no line is shown.
        assert!(is_moved.unwrap(), "{:?}, {pointer:?}", object.uuid);
        assert_eq!(around(&changed, object.uuid).last(), Some(&place.group));
        let Some(line) = place.line else { continue };
        // What was above the line and goes with it.
        let above = if own < line.gap { inside + 1 } else { 0 };
        let after = rows_in(&changed, open, NONE_EXPIRED, order);
        let found = after.iter().position(|row| row.uuid == object.uuid);
        assert_eq!(
            found,
            Some(line.gap - above),
            "{:?}, {pointer:?}, {order:?}",
            object.uuid
        );
        assert_eq!(after[line.gap - above].level, line.level);
        count += 1;
    }
    count
}

#[test]
fn the_line_decides_the_order_of_entries() {
    let entries = [(2, "d"), (3, "c"), (4, "b"), (5, "a")];
    let database = Database::new(group(1, vec![], &entries));
    // The rows are 1, 2, 3, 4, 5.
    let place = |object, row, part| {
        let (group, position, line) = fall(&database, &[1], object, (row, part, 1))?;
        assert_eq!(group, 1);
        Some((position?, line?.0))
    };
    assert_eq!(place(2, 4, UPPER), Some((2, 4)));
    assert_eq!(place(2, 4, LOWER), Some((3, 5)));
    assert_eq!(place(2, 9, UPPER), Some((3, 5)));
    assert_eq!(place(5, 1, UPPER), Some((0, 1)));
    assert_eq!(place(5, 0, LOWER), Some((0, 1)));
    assert_eq!(place(5, 2, 0.6), Some((2, 3)));
    assert_eq!(place(5, 2, UPPER), Some((1, 2)));
    // Both sides of the entry itself are the place where it is.
    for (row, part) in [(2, UPPER), (2, LOWER), (1, LOWER), (3, UPPER)] {
        assert_eq!(place(3, row, part), None);
    }
}

/// Where the user cannot choose the place in a group, the line says it, and the
/// entry goes to the end of the file's list.
#[test]
fn sorted_by_title_the_line_is_where_the_title_belongs() {
    let database = with_recycle_bin();
    let open = &[1, 2, 3];
    let rows = rows_in(&database, open, NONE_EXPIRED, TreeOrder::ByTitle);
    // Bin, Golf ( Alpha, Papa ), Mike ( Hotel, echo, Lima, Zulu ), Charlie, ...
    assert_eq!(
        numbers(&rows),
        [1, 4, 3, 32, 31, 2, 20, 22, 21, 23, 13, 12, 11]
    );
    let place = |object, row, part| {
        let pointer = Pointer {
            row,
            part,
            level: 9,
        };
        let place = drop_place(
            &rows,
            &database,
            TreeOrder::ByTitle,
            true,
            id(object),
            pointer,
        )?;
        assert_eq!(place.position, None);
        Some(place.line.unwrap().gap)
    };
    // "Papa" into "Mike", wherever the mouse is there.
    for (row, part) in [(7, UPPER), (8, LOWER), (9, LOWER)] {
        assert_eq!(place(31, row, part), Some(9));
    }
    // "Lima" from the top comes behind the other "Lima".
    assert_eq!(place(12, 7, UPPER), Some(9));
    // The group "Hotel" between "Golf" and "Mike".
    assert_eq!(place(20, 1, UPPER), Some(5));
    // In their own groups they stay.
    for object in [21, 22, 23] {
        for (row, part) in [(7, UPPER), (8, LOWER), (9, LOWER)] {
            assert_eq!(place(object, row, part), None);
        }
    }
    assert_eq!(place(3, 1, UPPER), None);
}

#[test]
fn the_recycle_bin_has_no_order_of_its_own() {
    let database = with_recycle_bin();
    let place = |object, pointer| fall(&database, &[1, 4, 40], object, pointer);
    // The rows are 1, 2, 3, 4, 40, 43, 44, 41, 42, 11, 12, 13.
    for (row, part) in [(7, UPPER), (8, UPPER), (8, LOWER), (5, UPPER), (6, LOWER)] {
        for object in [41, 42] {
            let place = place(object, (row, part, 9));
            assert!(place.is_none_or(|place| place.0 != 4), "{row}, {part}");
        }
    }
    assert_eq!(place(43, (6, LOWER, 9)), None);
    // Into it, and into a group in it: always to the end.
    assert_eq!(place(11, (7, UPPER, 9)), Some((4, None, Some((9, 2)))));
    assert_eq!(place(11, (5, UPPER, 9)), Some((40, None, Some((7, 3)))));
    // Out of it to every place.
    assert_eq!(place(42, (10, UPPER, 9)), Some((1, Some(1), Some((10, 1)))));
    // The bin itself has a place among the groups.
    assert_eq!(place(4, (1, UPPER, 9)), Some((1, Some(0), Some((1, 1)))));
}
