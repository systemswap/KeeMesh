//! Where something falls that is dragged over the tree (UI-15).
//!
//! The mouse is either on a group, and what is dragged goes into it, or at a
//! gap between two rows. A line in this gap then says how deep it falls, and
//! for a group also at which place.

use keemesh_core::model::{Database, Uuid};

use super::tree::{TreeRow, around, is_inside};

/// The part of a row at its upper and at its lower edge that means the gap
/// beside it.
const EDGE: f32 = 0.25;

/// Where the mouse is over the rows of the tree.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Pointer {
    /// The row below it. A number beyond the end is the space below the rows.
    pub(crate) row: usize,
    /// How far down it is in this row, from 0 to 1.
    pub(crate) part: f32,
    /// The level at whose indentation it is.
    pub(crate) level: usize,
}

/// What a drop does, and how the tree announces it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DropPlace {
    pub(crate) group: Uuid,
    /// The number that a group will have among the groups there. Without it,
    /// and always for an entry, the end.
    pub(crate) position: Option<usize>,
    /// The row of the group.
    pub(crate) row: usize,
    /// Without a line the mouse is on the group itself.
    pub(crate) line: Option<Line>,
}

/// The line at a gap between two rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Line {
    /// The number of rows above it.
    pub(crate) gap: usize,
    /// The level of what falls there.
    pub(crate) level: usize,
}

/// What the mouse means, whatever is dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spot {
    /// The group in this row.
    On(usize),
    At(Line),
}

/// Where a group or an entry falls that is let go now. `None` if it cannot be
/// moved there, or is there already.
///
/// `rows` are the visible ones of `database`, with the entries.
pub(crate) fn drop_place(
    rows: &[TreeRow],
    database: &Database,
    object: Uuid,
    pointer: Pointer,
) -> Option<DropPlace> {
    // The topmost group stays where it is.
    let parent = around(database, object).pop()?;
    let (row, line) = match spot(rows, pointer)? {
        Spot::On(row) => (row, None),
        Spot::At(line) => (row_around(rows, line)?, Some(line)),
    };
    let group = rows.get(row)?.uuid;
    if is_inside(database, group, object) {
        return None;
    }
    // Entries are sorted by title, so a line says nothing about their order.
    let mut position = line
        .filter(|_| database.group(object).is_some())
        .map(|line| groups_before(rows, row, line));
    if group == parent {
        let mut siblings = database.group(parent)?.groups.iter();
        let own = siblings.position(|group| group.uuid == object)?;
        // Without the group itself, those behind it move up.
        let new = position.map(|new| if own < new { new - 1 } else { new })?;
        if new == own {
            return None;
        }
        position = Some(new);
    }
    Some(DropPlace {
        group,
        position,
        row,
        line,
    })
}

fn spot(rows: &[TreeRow], pointer: Pointer) -> Option<Spot> {
    let Some(row) = rows.get(pointer.row) else {
        // Below everything. There is no gap in a topmost group that is closed.
        let end = Line {
            gap: rows.len(),
            level: 1,
        };
        return Some(if rows.first()?.is_expanded() {
            Spot::At(end)
        } else {
            Spot::On(0)
        });
    };
    let above = Line {
        gap: pointer.row,
        level: row.level,
    };
    let below = pointer.row + 1;
    let (is_upper, is_lower) = (pointer.part < EDGE, pointer.part >= 1.0 - EDGE);
    Some(if is_lower && row.is_expanded() {
        // Before everything else in this group.
        Spot::At(Line {
            gap: below,
            level: row.level + 1,
        })
    } else if row.level == 0 {
        // Nothing can be beside the topmost group.
        Spot::On(pointer.row)
    } else if is_lower {
        // Here several groups can end at once. The mouse chooses one of them.
        let next = rows.get(below).map_or(1, |next| next.level);
        let highest = next.clamp(1, row.level);
        Spot::At(Line {
            gap: below,
            level: pointer.level.clamp(highest, row.level),
        })
    } else if is_upper {
        Spot::At(above)
    } else if row.is_group() {
        Spot::On(pointer.row)
    } else if pointer.part < 0.5 {
        Spot::At(above)
    } else {
        Spot::At(Line {
            gap: below,
            ..above
        })
    })
}

/// The row of the group in which a line is.
fn row_around(rows: &[TreeRow], line: Line) -> Option<usize> {
    let mut above = rows.iter().take(line.gap);
    above.rposition(|row| row.level < line.level)
}

/// How many groups of the group in `row` are above a line in it.
fn groups_before(rows: &[TreeRow], row: usize, line: Line) -> usize {
    let above = rows.iter().take(line.gap).skip(row + 1);
    above
        .filter(|other| other.is_group() && other.level == line.level)
        .count()
}

#[cfg(test)]
mod tests;
