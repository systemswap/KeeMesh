//! The tree of the groups as a flat list of rows (UI-30).

use std::collections::BTreeSet;

use keemesh_core::model::{Database, Group, Time, Uuid};

use super::icon::IconRef;

/// A visible group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GroupRow {
    pub(crate) uuid: Uuid,
    /// 0 for the topmost group.
    pub(crate) level: usize,
    pub(crate) name: String,
    /// Entries directly in the group.
    pub(crate) count: usize,
    pub(crate) icon: IconRef,
    pub(crate) is_expandable: bool,
    pub(crate) is_expanded: bool,
    pub(crate) is_expired: bool,
}

/// The groups that are visible if those in `expanded` are open.
pub(crate) fn visible(database: &Database, expanded: &BTreeSet<Uuid>, now: Time) -> Vec<GroupRow> {
    let mut rows = Vec::new();
    // The groups that still have to be looked at, the next one last. The
    // depth of the tree comes from the file, so nothing here is recursive.
    let mut open: Vec<(&Group, usize)> = vec![(&database.root, 0)];
    while let Some((group, level)) = open.pop() {
        let is_expanded = expanded.contains(&group.uuid);
        rows.push(GroupRow {
            uuid: group.uuid,
            level,
            name: group.name().to_owned(),
            count: group.entries.len(),
            icon: IconRef::of_group(group),
            is_expandable: !group.groups.is_empty(),
            is_expanded: is_expanded && !group.groups.is_empty(),
            is_expired: group
                .times
                .as_ref()
                .is_some_and(|times| times.has_expired(now)),
        });
        if is_expanded {
            open.extend(group.groups.iter().rev().map(|group| (group, level + 1)));
        }
    }
    rows
}

/// The groups that are open according to the file. This is the state in which
/// a database is shown for the first time (UI-15).
pub(crate) fn expanded_in_file(database: &Database) -> BTreeSet<Uuid> {
    let mut expanded: BTreeSet<Uuid> = database
        .groups()
        .filter(|group| group.is_expanded())
        .map(|group| group.uuid)
        .collect();
    // A tree of one row looks like an empty database.
    expanded.insert(database.root.uuid);
    expanded
}

/// The groups around `group`, beginning with the topmost one. They have to be
/// open for it to be visible. Empty if the group does not exist.
pub(crate) fn above(database: &Database, group: Uuid) -> Vec<Uuid> {
    path_to(database, group)
        .iter()
        .rev()
        .skip(1)
        .rev()
        .map(|group| group.uuid)
        .collect()
}

/// The groups from the topmost one to `group`. Empty if it does not exist.
pub(crate) fn path_to(database: &Database, group: Uuid) -> Vec<&Group> {
    // Every group with the place of its parent in the list.
    let mut places: Vec<(&Group, Option<usize>)> = vec![(&database.root, None)];
    let mut next = 0;
    while let Some(&(current, _)) = places.get(next) {
        if current.uuid == group {
            let mut path = Vec::new();
            let mut place = Some(next);
            while let Some((group, parent)) = place.and_then(|place| places.get(place)) {
                path.push(*group);
                place = *parent;
            }
            path.reverse();
            return path;
        }
        places.extend(current.groups.iter().map(|group| (group, Some(next))));
        next += 1;
    }
    Vec::new()
}

/// Whether `group` is `ancestor` or lies in it.
pub(crate) fn is_inside(database: &Database, group: Uuid, ancestor: Uuid) -> bool {
    path_to(database, group)
        .iter()
        .any(|group| group.uuid == ancestor)
}

/// Whether a group or an entry can be moved to `target`, for the pointer while
/// it is dragged. The core decides when it happens.
pub(crate) fn can_move_to(database: &Database, object: Uuid, target: Uuid) -> bool {
    if database.group(object).is_some() {
        let parent = above(database, object).last().copied();
        // The topmost group stays, and no group goes into itself.
        parent.is_some_and(|parent| parent != target) && !is_inside(database, target, object)
    } else {
        let path = super::path_to_entry(database, object);
        path.last().is_some_and(|parent| parent.uuid != target)
    }
}

/// A key that moves the selection in the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Up,
    Down,
    /// With the number of rows of a page.
    PageUp(usize),
    PageDown(usize),
    Home,
    End,
    Collapse,
    Expand,
}

/// What a key does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// This row is selected now. It can be the one from before.
    Select(usize),
    /// This row opens or closes.
    Toggle(usize),
}

/// What a key does if the row `current` is selected.
pub(crate) fn step(rows: &[GroupRow], current: Option<usize>, step: Step) -> Outcome {
    let last = rows.len().saturating_sub(1);
    let Some((current, row)) = current.and_then(|index| Some((index, rows.get(index)?))) else {
        return Outcome::Select(0);
    };
    let target = match step {
        Step::Up => current.saturating_sub(1),
        Step::Down => current + 1,
        Step::PageUp(page) => current.saturating_sub(page),
        Step::PageDown(page) => current.saturating_add(page),
        Step::Home => 0,
        Step::End => last,
        Step::Collapse if row.is_expanded => return Outcome::Toggle(current),
        // On a closed group the key leads to the group around it.
        Step::Collapse => {
            let mut above = rows.iter().take(current);
            above
                .rposition(|other| other.level < row.level)
                .unwrap_or(current)
        }
        Step::Expand if row.is_expandable && !row.is_expanded => return Outcome::Toggle(current),
        Step::Expand if row.is_expanded => current + 1,
        Step::Expand => current,
    };
    Outcome::Select(target.min(last))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(number: u8, groups: Vec<Group>) -> Group {
        let mut group = Group::with_uuid(Uuid::from_bytes([number; 16]));
        group.groups = groups;
        group
    }

    fn id(number: u8) -> Uuid {
        Uuid::from_bytes([number; 16])
    }

    /// 1 ( 2 ( 3, 4 ), 5 )
    fn database() -> Database {
        Database::new(group(
            1,
            vec![
                group(2, vec![group(3, vec![]), group(4, vec![])]),
                group(5, vec![]),
            ],
        ))
    }

    fn numbers(rows: &[GroupRow]) -> Vec<u8> {
        rows.iter().map(|row| row.uuid.as_bytes()[0]).collect()
    }

    #[test]
    fn only_groups_in_open_groups_are_visible() {
        let (database, now) = (database(), Time::now());
        let rows = |open: &[u8]| visible(&database, &open.iter().map(|&n| id(n)).collect(), now);
        assert_eq!(numbers(&rows(&[])), [1]);
        assert_eq!(numbers(&rows(&[1])), [1, 2, 5]);
        assert_eq!(numbers(&rows(&[1, 2])), [1, 2, 3, 4, 5]);
        // An open group in a closed one waits for that one.
        assert_eq!(numbers(&rows(&[2])), [1]);
        let levels: Vec<usize> = rows(&[1, 2]).iter().map(|row| row.level).collect();
        assert_eq!(levels, [0, 1, 2, 2, 1]);
    }

    #[test]
    fn a_group_without_groups_is_neither_open_nor_closed() {
        let rows = visible(&database(), &BTreeSet::from([id(1), id(5)]), Time::now());
        assert!(!rows[2].is_expandable && !rows[2].is_expanded);
    }

    #[test]
    fn the_way_to_a_group() {
        let database = database();
        assert_eq!(above(&database, id(4)), [id(1), id(2)]);
        assert_eq!(above(&database, id(1)), []);
        assert_eq!(above(&database, id(9)), []);
        assert!(is_inside(&database, id(4), id(2)));
        assert!(is_inside(&database, id(2), id(2)));
        assert!(!is_inside(&database, id(5), id(2)));
    }

    #[test]
    fn what_is_dragged_goes_only_where_it_can_be() {
        let mut database = database();
        let entry = keemesh_core::model::Entry::with_uuid(id(20));
        database.group_mut(id(3)).unwrap().entries.push(entry);
        let can = |object, target| can_move_to(&database, id(object), id(target));
        assert!(can(2, 5) && can(3, 1) && can(20, 4) && can(20, 1));
        // Where it is already, into itself, below itself, the topmost group.
        assert!(!can(3, 2) && !can(2, 2) && !can(2, 4) && !can(1, 5) && !can(20, 3));
        assert!(!can(9, 1));
    }

    #[test]
    fn keys_move_through_the_tree() {
        let rows = visible(&database(), &BTreeSet::from([id(1), id(2)]), Time::now());
        let step = |current, key| step(&rows, Some(current), key);
        assert_eq!(step(0, Step::Up), Outcome::Select(0));
        assert_eq!(step(4, Step::Down), Outcome::Select(4));
        assert_eq!(step(0, Step::PageDown(3)), Outcome::Select(3));
        assert_eq!(step(4, Step::PageUp(9)), Outcome::Select(0));
        assert_eq!(step(3, Step::Collapse), Outcome::Select(1));
        assert_eq!(step(1, Step::Collapse), Outcome::Toggle(1));
        assert_eq!(step(1, Step::Expand), Outcome::Select(2));
        assert_eq!(step(4, Step::Expand), Outcome::Select(4));
        assert_eq!(super::step(&rows, None, Step::Down), Outcome::Select(0));
    }

    #[test]
    fn the_topmost_group_is_open_at_first() {
        assert!(expanded_in_file(&database()).contains(&id(1)));
    }
}
