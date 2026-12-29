//! The fine vertical lines in the tree that show what belongs to a group
//! (UI-15).
//!
//! The line of a group begins below its arrow and runs beside everything that
//! is visible in the group. Each row draws its own piece of the lines that pass
//! it, so a line is there as well when the group itself has been scrolled away.

use std::ops::RangeInclusive;

use super::tree::TreeRow;

/// Groups from this level on have no line. The rows in them are not indented
/// any further (UI-21), so it would run through the arrows of these rows.
const LEVELS_WITH_A_LINE: usize = 5;

/// The pieces of lines in a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Lines {
    /// How many lines pass the row: those of the levels from 0 to one below
    /// this number. They belong to the groups around it.
    pub(crate) passing: usize,
    /// Whether the line of the row itself begins below its arrow.
    pub(crate) has_beginning: bool,
}

/// The line that stands out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Highlight {
    /// The level of its group.
    pub(crate) level: usize,
    /// The row of the group, where the line begins, up to the last row in it.
    pub(crate) rows: RangeInclusive<usize>,
}

/// The lines in a row.
pub(crate) fn lines(row: &TreeRow) -> Lines {
    Lines {
        passing: row.level.min(LEVELS_WITH_A_LINE),
        has_beginning: has_line(row),
    }
}

/// The line of the group in the row `marked`, or of the group in which the
/// entry in this row lies. `None` if this group has no line, for example
/// because it is closed.
pub(crate) fn highlight(rows: &[TreeRow], marked: Option<usize>) -> Option<Highlight> {
    let marked = marked?;
    let row = rows.get(marked)?;
    let group = if row.is_group() {
        marked
    } else {
        let mut above = rows.iter().take(marked);
        above.rposition(|other| other.level < row.level)?
    };
    let own = rows.get(group).filter(|row| has_line(row))?;
    let below = rows.iter().skip(group + 1);
    let inside = below.take_while(|row| row.level > own.level).count();
    Some(Highlight {
        level: own.level,
        rows: group..=group + inside,
    })
}

/// Only an open group has something beside which a line can run.
fn has_line(row: &TreeRow) -> bool {
    row.is_expanded() && row.level < LEVELS_WITH_A_LINE
}

#[cfg(test)]
mod tests {
    use keemesh_core::model::Database;

    use super::*;
    use crate::presenter::tree::{
        around,
        tests::{NONE_EXPIRED, database, group, id, numbers, rows_of},
    };

    /// The numbers of the rows beside which the line of the marked one stands
    /// out, the group first, and its level.
    fn highlighted(database: &Database, open: &[u8], marked: u8) -> Option<(Vec<u8>, usize)> {
        let rows = rows_of(database, open, NONE_EXPIRED);
        let numbers = numbers(&rows);
        let marked = numbers.iter().position(|number| *number == marked);
        let highlight = highlight(&rows, marked)?;
        Some((numbers[highlight.rows].to_vec(), highlight.level))
    }

    #[test]
    fn every_open_group_around_a_row_has_a_line_beside_it() {
        let database = database();
        for open in [&[1, 2, 3, 5][..], &[1, 2], &[1, 5], &[1], &[]] {
            for row in rows_of(&database, open, NONE_EXPIRED) {
                let lines = lines(&row);
                // What is around a visible row is open, from level 0 on.
                assert_eq!(lines.passing, around(&database, row.uuid).len());
                let number = row.uuid.as_bytes()[0];
                assert_eq!(lines.has_beginning, open.contains(&number), "{number}");
            }
        }
    }

    #[test]
    fn a_group_that_is_closed_or_empty_has_no_line() {
        let database = database();
        // 4 is empty, 3 and 5 are closed.
        for number in [3, 4, 5] {
            assert_eq!(highlighted(&database, &[1, 2, 4], number), None);
        }
        assert_eq!(highlighted(&database, &[], 1), None);
        assert_eq!(highlight(&[], Some(0)), None);
        assert_eq!(highlight(&[], None), None);
    }

    #[test]
    fn the_line_of_the_selected_group_runs_beside_all_that_is_in_it() {
        let database = database();
        let all = &[1, 2, 3, 5];
        let line = |number| highlighted(&database, all, number);
        assert_eq!(line(3), Some((vec![3, 30], 2)));
        // Groups in it are passed as well.
        assert_eq!(line(2), Some((vec![2, 3, 30, 4], 1)));
        assert_eq!(line(5).unwrap().0[0], 5);
        assert_eq!(line(5).unwrap().0.len(), 4);
        // Up to the last row of the tree.
        assert_eq!(line(1).unwrap().0.len(), 10);
    }

    /// Another group of the same level has the same place, but not this line.
    #[test]
    fn an_entry_stands_for_the_group_in_which_it_lies() {
        let database = database();
        let all = &[1, 2, 3, 5];
        assert_eq!(
            highlighted(&database, all, 30),
            highlighted(&database, all, 3)
        );
        for entry in [50, 51, 52] {
            assert_eq!(
                highlighted(&database, all, entry),
                highlighted(&database, all, 5)
            );
        }
        // It comes behind the groups of its group.
        assert_eq!(
            highlighted(&database, all, 10),
            highlighted(&database, all, 1)
        );
    }

    /// 1 to 8 are in each other, and the entry 80 is in the last one.
    #[test]
    fn where_nothing_is_indented_any_more_no_line_begins() {
        let mut inner = group(8, vec![], &[(80, "deep")]);
        for number in (1..8).rev() {
            inner = group(number, vec![inner], &[]);
        }
        let database = Database::new(inner);
        let open = &[1, 2, 3, 4, 5, 6, 7, 8];
        let rows = rows_of(&database, open, NONE_EXPIRED);
        let passing: Vec<usize> = rows.iter().map(|row| lines(row).passing).collect();
        assert_eq!(passing, [0, 1, 2, 3, 4, 5, 5, 5, 5]);
        let begins = rows.iter().filter(|row| lines(row).has_beginning).count();
        assert_eq!(begins, 5);
        let last = highlighted(&database, open, 5).unwrap();
        assert_eq!(last, (vec![5, 6, 7, 8, 80], 4));
        assert_eq!(highlighted(&database, open, 6), None);
        assert_eq!(highlighted(&database, open, 80), None);
        assert!(id(80) == rows[8].uuid);
    }
}
