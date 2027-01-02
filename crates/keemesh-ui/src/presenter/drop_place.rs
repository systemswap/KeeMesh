//! Where something falls that is dragged over the tree (UI-15).
//!
//! The mouse is either on a group, and what is dragged goes into it, or at a
//! gap between two rows. A line then says how deep it falls and at which place.
//! It is always where the row really comes: a group has first its groups and
//! then its entries, so an entry that is held between two groups falls behind
//! the last entry, as it does in a group without a line.

use keemesh_core::{
    edit,
    model::{Database, Entry, Uuid, field_name},
    refs::References,
};

use super::{
    entries::EntryRow,
    shortened::{LINE, beginning},
    shown_text, sort_key,
    tree::{TreeOrder, TreeRow, around, is_inside},
};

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
    /// The number that the object will have among the groups or the entries
    /// there, see [`edit::move_to`]. Without it, the end.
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
/// `rows` are the visible ones of `database` in this order. If they are without
/// the entries, an entry from the list can only go into a group: the tree has no
/// place to show where it would be among the others.
pub(crate) fn drop_place(
    rows: &[TreeRow],
    database: &Database,
    order: TreeOrder,
    has_entries: bool,
    object: Uuid,
    pointer: Pointer,
) -> Option<DropPlace> {
    // The topmost group stays where it is.
    let parent = around(database, object).pop()?;
    let spot = if has_entries || database.group(object).is_some() {
        spot(rows, pointer)?
    } else {
        // Below everything is the topmost group.
        Spot::On(
            Some(pointer.row)
                .filter(|row| *row < rows.len())
                .unwrap_or(0),
        )
    };
    let (row, line) = match spot {
        Spot::On(row) => (row, None),
        Spot::At(line) => (row_around(rows, line)?, Some(line)),
    };
    let group = rows.get(row)?.uuid;
    if is_inside(database, group, object) {
        return None;
    }
    let Some(line) = line else {
        return (group != parent).then_some(DropPlace {
            group,
            position: None,
            row,
            line: None,
        });
    };
    let is_group = database.group(object).is_some();
    let members = Members::of(rows, row, line.level, is_group);
    let can_choose = order == TreeOrder::Own && !is_in_recycle_bin(database, group);
    let (position, number) = if can_choose {
        let is_among_groups =
            !is_group && members.rows.first().is_some_and(|first| line.gap < *first);
        let number = if is_among_groups {
            members.rows.len()
        } else {
            members.above(line.gap)
        };
        let own = own_place(database, parent, object).filter(|_| group == parent);
        // Without the object itself, those behind it move up.
        let new = own.map_or(number, |own| number - usize::from(own < number));
        if own == Some(new) {
            return None;
        }
        (Some(new), number)
    } else if group == parent {
        return None;
    } else if order == TreeOrder::ByTitle {
        (
            None,
            members.place_by_title(rows, &title(database, object)?),
        )
    } else {
        (None, members.rows.len())
    };
    Some(DropPlace {
        group,
        position,
        row,
        line: Some(Line {
            gap: members.gap(number),
            level: line.level,
        }),
    })
}

/// Whether a group is the recycle bin or lies in it. Its content has no order
/// of its own.
pub(crate) fn is_in_recycle_bin(database: &Database, group: Uuid) -> bool {
    edit::recycle_bin(database).is_some_and(|bin| is_inside(database, group, bin.uuid))
}

/// The number of a group or an entry among those of its kind in its group.
pub(crate) fn own_place(database: &Database, parent: Uuid, object: Uuid) -> Option<usize> {
    let parent = database.group(parent)?;
    let mut groups = parent.groups.iter().map(|group| group.uuid);
    let mut entries = parent.entries.iter().map(Entry::uuid);
    let is_object = |uuid| uuid == object;
    groups
        .position(is_object)
        .or_else(|| entries.position(is_object))
}

/// What the tree shows of a group or an entry, and what it is sorted by.
fn title(database: &Database, object: Uuid) -> Option<String> {
    if let Some(group) = database.group(object) {
        return Some(beginning(group.name(), LINE).into_owned());
    }
    let entry = database.entry(object)?;
    shown_text(
        &mut References::new(database),
        entry,
        field_name::TITLE,
        LINE,
    )
    .ok()
}

/// The groups or the entries of an open group.
struct Members {
    /// Their rows.
    rows: Vec<usize>,
    /// The gap behind the last one of them.
    end: usize,
}

impl Members {
    /// Those of one kind in the group in `row`, whose members have this level.
    fn of(rows: &[TreeRow], row: usize, level: usize, are_groups: bool) -> Self {
        let inside = rows.iter().enumerate().skip(row + 1);
        let inside = inside.take_while(|(_, other)| other.level >= level);
        let mut members = Self {
            rows: Vec::new(),
            end: row + 1,
        };
        for (place, other) in inside {
            let is_member = other.level == level;
            if is_member && other.is_group() == are_groups {
                members.rows.push(place);
            } else if is_member && are_groups {
                // The entries begin here.
                break;
            }
            members.end = place + 1;
        }
        members
    }

    /// How many of them are above a gap.
    fn above(&self, gap: usize) -> usize {
        self.rows.iter().filter(|row| **row < gap).count()
    }

    /// The gap before the one with this number, or behind the last one.
    fn gap(&self, number: usize) -> usize {
        self.rows.get(number).copied().unwrap_or(self.end)
    }

    /// How many of them come before a title. What falls into a group is the last
    /// one there with the same title.
    fn place_by_title(&self, rows: &[TreeRow], title: &str) -> usize {
        let title = sort_key(title);
        let titles = self.rows.iter().filter_map(|row| rows.get(*row));
        titles
            .take_while(|row| sort_key(&row.title) <= title)
            .count()
    }
}
/// Where an entry falls in the list of its group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ListPlace {
    /// The number of rows above the line.
    pub(crate) gap: usize,
    /// The number that the entry will have.
    pub(crate) position: usize,
    /// The entry above the line.
    pub(crate) above: Option<Uuid>,
}

/// Where an entry falls that is let go at a gap of the list, which shows its
/// group in the order of the file. `None` if it is there already or is not in
/// the list. A gap beyond the end is the end.
pub(crate) fn place_in_list(entries: &[EntryRow], entry: Uuid, gap: usize) -> Option<ListPlace> {
    let own = entries.iter().position(|row| row.uuid == entry)?;
    let gap = gap.min(entries.len());
    // Without the entry itself, those behind it move up.
    let position = gap - usize::from(own < gap);
    let above = gap.checked_sub(1).and_then(|above| entries.get(above));
    (position != own).then_some(ListPlace {
        gap,
        position,
        above: above.map(|row| row.uuid),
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

#[cfg(test)]
mod tests;
