use super::*;
use crate::presenter::tree::tests::{NONE_EXPIRED, database, group, id, rows_of};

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
    let place = drop_place(&rows, database, id(object), Pointer { row, part, level })?;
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
    // Below 4 and above 5 on the topmost level, and between 3 and 4.
    assert_eq!(small(30, (5, UPPER, RIGHT)), Some((1, None, Some((5, 1)))));
    assert_eq!(small(30, (4, UPPER, 0)), Some((2, None, Some((4, 2)))));
    let closed = |pointer| fall(&database(), &[1], 50, pointer);
    // The rows are 1, 2, 5, 10.
    assert_eq!(closed((1, LOWER, RIGHT)), Some((1, None, Some((2, 1)))));
    assert_eq!(closed((2, UPPER, RIGHT)), Some((1, None, Some((2, 1)))));
}

#[test]
fn beside_an_entry_is_the_group_in_which_it_is() {
    // The line is at the gap that is nearer.
    assert_eq!(small(10, (3, UPPER, 0)), Some((3, None, Some((3, 3)))));
    assert_eq!(small(10, (3, MIDDLE, 0)), Some((3, None, Some((3, 3)))));
    assert_eq!(small(10, (3, 0.6, 0)), Some((3, None, Some((4, 3)))));
    assert_eq!(small(30, (6, MIDDLE, 0)), Some((1, None, Some((6, 1)))));
    // For a group this is behind the other groups.
    assert_eq!(small(5, (3, MIDDLE, 0)), Some((3, Some(0), Some((3, 3)))));
    assert_eq!(small(3, (6, MIDDLE, 0)), Some((1, Some(2), Some((6, 1)))));
}

#[test]
fn below_the_last_row_is_the_topmost_group() {
    assert_eq!(small(30, (7, MIDDLE, RIGHT)), Some((1, None, Some((7, 1)))));
    let far = Some((1, Some(2), Some((7, 1))));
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
    assert_eq!(small(10, (1, LOWER, 0)), Some((2, None, Some((2, 2)))));
}

#[test]
fn nothing_goes_above_the_topmost_group() {
    assert_eq!(small(30, (0, UPPER, 0)), Some((1, None, None)));
    assert_eq!(small(3, (0, UPPER, 0)), Some((1, None, None)));
}

/// The rows are 1, 2, 3, 4, 40, 5: at the end of the entry 40 three groups end
/// at once.
fn deep(object: u8, pointer: (usize, f32, usize)) -> Option<Place> {
    let innermost = group(4, vec![], &[(40, "d")]);
    let outer = group(2, vec![group(3, vec![innermost], &[])], &[]);
    let database = Database::new(group(1, vec![outer, group(5, vec![], &[(50, "e")])], &[]));
    fall(&database, &[1, 2, 3, 4], object, pointer)
}

#[test]
fn where_several_groups_end_the_mouse_chooses_the_level() {
    let place = |level| deep(50, (4, LOWER, level));
    assert_eq!(place(RIGHT), Some((4, None, Some((5, 4)))));
    assert_eq!(place(4), Some((4, None, Some((5, 4)))));
    assert_eq!(place(3), Some((3, None, Some((5, 3)))));
    assert_eq!(place(2), Some((2, None, Some((5, 2)))));
    assert_eq!(place(1), Some((1, None, Some((5, 1)))));
    assert_eq!(place(0), Some((1, None, Some((5, 1)))));
    // The group comes behind the one that ends there.
    let place = |level| deep(5, (4, LOWER, level));
    assert_eq!(place(4), Some((4, Some(0), Some((5, 4)))));
    assert_eq!(place(3), Some((3, Some(1), Some((5, 3)))));
    assert_eq!(place(2), Some((2, Some(1), Some((5, 2)))));
    // There it is already.
    assert_eq!(place(1), None);
    // Only the lower edge is so.
    assert_eq!(deep(50, (4, 0.7, 1)), Some((4, None, Some((5, 4)))));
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
    assert_eq!(place(3), Some((3, Some(0), Some((5, 3)))));
}

#[test]
fn the_level_is_not_deeper_than_what_goes_on_below() {
    // 4 comes after 30 in the same group as 3.
    assert_eq!(small(10, (3, LOWER, 0)), Some((2, None, Some((4, 2)))));
    assert_eq!(small(10, (3, LOWER, 3)), Some((3, None, Some((4, 3)))));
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
