//! The tree of the groups and their entries as a flat list of rows (UI-15,
//! UI-30).

use std::collections::BTreeSet;

use keemesh_core::{
    model::{Database, Entry, Group, Time, Uuid, field_name},
    refs::References,
};

use super::{
    icon::IconRef,
    shortened::{LINE, beginning},
    shown_text, sort_key,
};

/// A visible group or entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TreeRow {
    pub(crate) uuid: Uuid,
    /// 0 for the topmost group.
    pub(crate) level: usize,
    pub(crate) title: String,
    pub(crate) icon: IconRef,
    pub(crate) is_expired: bool,
    pub(crate) kind: Kind,
}

/// What only a group or only an entry has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Kind {
    Group {
        /// Entries directly in the group.
        count: usize,
        is_expandable: bool,
        is_expanded: bool,
    },
    Entry {
        user_name: String,
        has_attachments: bool,
    },
}

impl TreeRow {
    pub(crate) fn is_group(&self) -> bool {
        matches!(self.kind, Kind::Group { .. })
    }

    fn is_expandable(&self) -> bool {
        matches!(
            self.kind,
            Kind::Group {
                is_expandable: true,
                ..
            }
        )
    }

    pub(crate) fn is_expanded(&self) -> bool {
        matches!(
            self.kind,
            Kind::Group {
                is_expanded: true,
                ..
            }
        )
    }
}

/// What a tree consists of.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Members<'a> {
    /// Groups only, to choose one of them.
    Groups,
    /// Groups and entries. Which entries have expired is known already.
    All { expired: &'a BTreeSet<Uuid> },
}

/// The order of what is in a group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum TreeOrder {
    /// That of the file, which the user can change.
    #[default]
    Own,
    ByTitle,
}

/// The rows that are visible if the groups in `expanded` are open. In a group
/// its subgroups come first, then its entries.
pub(crate) fn visible(
    database: &Database,
    expanded: &BTreeSet<Uuid>,
    members: Members<'_>,
    order: TreeOrder,
    now: Time,
) -> Vec<TreeRow> {
    visible_in(database, &database.root, expanded, members, order, now)
}

/// The same for the tree below one group.
fn visible_in(
    database: &Database,
    topmost: &Group,
    expanded: &BTreeSet<Uuid>,
    members: Members<'_>,
    order: TreeOrder,
    now: Time,
) -> Vec<TreeRow> {
    enum Next<'a> {
        Group(&'a Group),
        EntriesOf(&'a Group),
    }
    let mut references = References::new(database);
    let mut rows = Vec::new();
    // What still has to be looked at, the next one last. The depth of the tree
    // comes from the file, so nothing here is recursive.
    let mut open = vec![(Next::Group(topmost), 0)];
    while let Some((next, level)) = open.pop() {
        let group = match (next, members) {
            (Next::Group(group), _) => group,
            (Next::EntriesOf(group), Members::All { expired }) => {
                let entries = group.entries.iter();
                let new = entries.map(|entry| entry_row(&mut references, entry, level, expired));
                let first = rows.len();
                rows.extend(new);
                if order == TreeOrder::ByTitle {
                    rows[first..].sort_by_cached_key(|row: &TreeRow| sort_key(&row.title));
                }
                continue;
            }
            (Next::EntriesOf(_), Members::Groups) => continue,
        };
        let has_entries = matches!(members, Members::All { .. }) && !group.entries.is_empty();
        let is_expandable = has_entries || !group.groups.is_empty();
        let is_expanded = is_expandable && expanded.contains(&group.uuid);
        rows.push(TreeRow {
            uuid: group.uuid,
            level,
            title: beginning(group.name(), LINE).into_owned(),
            icon: IconRef::of_group(group),
            is_expired: group
                .times
                .as_ref()
                .is_some_and(|times| times.has_expired(now)),
            kind: Kind::Group {
                count: group.entries.len(),
                is_expandable,
                is_expanded,
            },
        });
        if is_expanded {
            open.push((Next::EntriesOf(group), level + 1));
            let mut groups: Vec<&Group> = group.groups.iter().collect();
            if order == TreeOrder::ByTitle {
                groups.sort_by_cached_key(|group| sort_key(&beginning(group.name(), LINE)));
            }
            let groups = groups.into_iter().rev();
            open.extend(groups.map(|group| (Next::Group(group), level + 1)));
        }
    }
    rows
}

/// The rows of one group alone, for a list that goes into a group instead of
/// unfolding it (UI-21).
pub(crate) fn inside(
    database: &Database,
    group: Uuid,
    expired: &BTreeSet<Uuid>,
    order: TreeOrder,
    now: Time,
) -> Vec<TreeRow> {
    let Some(topmost) = database.group(group) else {
        return Vec::new();
    };
    let (open, members) = (BTreeSet::from([group]), Members::All { expired });
    let mut rows = visible_in(database, topmost, &open, members, order, now);
    // The group itself is the page and not a row of it.
    rows.retain(|row| row.uuid != group);
    for row in &mut rows {
        row.level = 0;
    }
    rows
}

fn entry_row<'a>(
    references: &mut References<'a>,
    entry: &'a Entry,
    level: usize,
    expired: &BTreeSet<Uuid>,
) -> TreeRow {
    let mut text = |field| {
        // Without enough memory to follow a reference, the row shows it as it
        // is. A row that is missing would look like a lost entry.
        shown_text(references, entry, field, LINE)
            .unwrap_or_else(|_| beginning(entry.current.text(field), LINE).into_owned())
    };
    TreeRow {
        uuid: entry.uuid(),
        level,
        title: text(field_name::TITLE),
        icon: IconRef::of_version(&entry.current),
        is_expired: expired.contains(&entry.uuid()),
        kind: Kind::Entry {
            user_name: text(field_name::USER_NAME),
            has_attachments: !entry.current.attachments.is_empty(),
        },
    }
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

/// The groups from the topmost one to `object`: to the group itself, or to the
/// one in which the entry lies. Empty if it does not exist.
pub(crate) fn path_to(database: &Database, object: Uuid) -> Vec<&Group> {
    // Every group with the place of its parent in the list.
    let mut places: Vec<(&Group, Option<usize>)> = vec![(&database.root, None)];
    let mut next = 0;
    while let Some(&(current, _)) = places.get(next) {
        let mut entries = current.entries.iter();
        if current.uuid == object || entries.any(|entry| entry.uuid() == object) {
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

/// The groups around a group or an entry, beginning with the topmost one. They
/// have to be open for it to be visible; the last one is the group in which it
/// lies.
pub(crate) fn around(database: &Database, object: Uuid) -> Vec<Uuid> {
    let path = path_to(database, object);
    let groups = path.iter().map(|group| group.uuid);
    groups.filter(|group| *group != object).collect()
}

/// Whether `group` is `ancestor` or lies in it.
pub(crate) fn is_inside(database: &Database, group: Uuid, ancestor: Uuid) -> bool {
    path_to(database, group)
        .iter()
        .any(|group| group.uuid == ancestor)
}

/// Where a group or an entry is to be seen: its row, or that of the innermost
/// group around it that is visible.
pub(crate) fn place_of(rows: &[TreeRow], database: &Database, object: Uuid) -> Option<usize> {
    let row_of = |object: Uuid| rows.iter().position(|row| row.uuid == object);
    row_of(object).or_else(|| around(database, object).into_iter().rev().find_map(row_of))
}

/// Whether a group or an entry can be moved to `target`, for the pointer while
/// it is dragged. The core decides when it happens.
pub(crate) fn can_move_to(database: &Database, object: Uuid, target: Uuid) -> bool {
    let parent = around(database, object).last().copied();
    // The topmost group stays, and no group goes into itself.
    parent.is_some_and(|parent| parent != target) && !is_inside(database, target, object)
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
pub(crate) fn step(rows: &[TreeRow], current: Option<usize>, step: Step) -> Outcome {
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
        Step::Collapse if row.is_expanded() => return Outcome::Toggle(current),
        // On an entry or a closed group the key leads to the group around it.
        Step::Collapse => {
            let mut above = rows.iter().take(current);
            above
                .rposition(|other| other.level < row.level)
                .unwrap_or(current)
        }
        Step::Expand if row.is_expandable() && !row.is_expanded() => {
            return Outcome::Toggle(current);
        }
        Step::Expand if row.is_expanded() => current + 1,
        Step::Expand => current,
    };
    Outcome::Select(target.min(last))
}

#[cfg(test)]
pub(super) mod tests {
    use keemesh_core::secret::SharedText;

    use super::*;

    pub(in crate::presenter) fn id(number: u8) -> Uuid {
        Uuid::from_bytes([number; 16])
    }

    pub(in crate::presenter) fn group(
        number: u8,
        groups: Vec<Group>,
        entries: &[(u8, &str)],
    ) -> Group {
        let mut group = Group::with_uuid(id(number));
        group.groups = groups;
        for (number, title) in entries {
            let mut entry = Entry::with_uuid(id(*number));
            let title = SharedText::copy_of(title).unwrap();
            entry.current.set_field(field_name::TITLE, title, false);
            group.entries.push(entry);
        }
        group
    }

    /// 1 ( 2 ( 3, 4 ), 5 ) with entries in 1, 3 and 5.
    pub(in crate::presenter) fn database() -> Database {
        let inner = vec![group(3, vec![], &[(30, "c")]), group(4, vec![], &[])];
        let outer = vec![
            group(2, inner, &[]),
            group(5, vec![], &[(50, "b"), (51, "A"), (52, "")]),
        ];
        Database::new(group(1, outer, &[(10, "z")]))
    }

    pub(in crate::presenter) fn rows_of(
        database: &Database,
        open: &[u8],
        members: Members<'_>,
    ) -> Vec<TreeRow> {
        rows_in(database, open, members, TreeOrder::Own)
    }

    pub(in crate::presenter) fn rows_in(
        database: &Database,
        open: &[u8],
        members: Members<'_>,
        order: TreeOrder,
    ) -> Vec<TreeRow> {
        let open = open.iter().map(|&number| id(number)).collect();
        visible(database, &open, members, order, Time::now())
    }

    pub(in crate::presenter) fn numbers(rows: &[TreeRow]) -> Vec<u8> {
        rows.iter().map(|row| row.uuid.as_bytes()[0]).collect()
    }

    pub(in crate::presenter) const NONE_EXPIRED: Members<'_> = Members::All {
        expired: &BTreeSet::new(),
    };

    #[test]
    fn a_group_shows_its_groups_and_then_its_entries() {
        let database = database();
        let rows = |open: &[u8]| rows_of(&database, open, NONE_EXPIRED);
        assert_eq!(numbers(&rows(&[])), [1]);
        assert_eq!(numbers(&rows(&[1])), [1, 2, 5, 10]);
        // In the order of the file.
        assert_eq!(numbers(&rows(&[1, 5])), [1, 2, 5, 50, 51, 52, 10]);
        // An open group in a closed one waits for that one.
        assert_eq!(numbers(&rows(&[2])), [1]);
        let levels: Vec<usize> = rows(&[1, 2, 3]).iter().map(|row| row.level).collect();
        assert_eq!(levels, [0, 1, 2, 3, 2, 1, 1]);
    }

    #[test]
    fn the_tree_can_be_sorted_by_title() {
        let mut database = database();
        for (group, name) in database.root.groups.iter_mut().zip(["b", "A"]) {
            group.name = Some(SharedText::copy_of(name).unwrap());
        }
        let rows = |members| rows_in(&database, &[1, 5], members, TreeOrder::ByTitle);
        // Upper case and lower case are the same, no title comes first. The
        // groups are still before the entries.
        assert_eq!(numbers(&rows(NONE_EXPIRED)), [1, 5, 52, 51, 50, 2, 10]);
        assert_eq!(numbers(&rows(Members::Groups)), [1, 5, 2]);
    }

    #[test]
    fn to_choose_a_group_there_are_no_entries() {
        let database = database();
        let rows = rows_of(&database, &[1, 2, 3, 5], Members::Groups);
        assert_eq!(numbers(&rows), [1, 2, 3, 4, 5]);
        assert!(!rows[2].is_expandable() && !rows[2].is_expanded());
        assert!(matches!(rows[4].kind, Kind::Group { count: 3, .. }));
    }

    #[test]
    fn only_a_group_with_something_in_it_opens() {
        let database = database();
        let rows = rows_of(&database, &[1, 2, 4, 5], NONE_EXPIRED);
        let states = rows.iter().map(|row| {
            let number = row.uuid.as_bytes()[0];
            (number, row.is_expandable(), row.is_expanded())
        });
        let groups: Vec<_> = states.filter(|(number, ..)| *number < 10).collect();
        let expected = [
            (1, true, true),
            (2, true, true),
            (3, true, false),
            (4, false, false),
            (5, true, true),
        ];
        assert_eq!(groups, expected);
    }

    #[test]
    fn an_entry_that_has_expired_is_marked() {
        let (database, expired) = (database(), BTreeSet::from([id(50)]));
        let members = Members::All { expired: &expired };
        let rows = rows_of(&database, &[1, 5], members);
        let expired: Vec<_> = rows.into_iter().filter(|row| row.is_expired).collect();
        assert_eq!(numbers(&expired), [50]);
    }

    #[test]
    fn the_way_to_a_group_and_to_an_entry() {
        let database = database();
        assert_eq!(around(&database, id(4)), [id(1), id(2)]);
        assert_eq!(around(&database, id(30)), [id(1), id(2), id(3)]);
        assert_eq!(around(&database, id(1)), []);
        assert_eq!(around(&database, id(9)), []);
        assert_eq!(path_to(&database, id(4)).len(), 3);
        assert!(is_inside(&database, id(4), id(2)));
        assert!(is_inside(&database, id(2), id(2)));
        assert!(!is_inside(&database, id(5), id(2)));
    }

    #[test]
    fn what_is_hidden_is_to_be_seen_at_the_group_around_it() {
        let database = database();
        let place = |open: &[u8], object| {
            let rows = rows_of(&database, open, NONE_EXPIRED);
            let place = place_of(&rows, &database, id(object));
            place.map(|place| numbers(&rows)[place])
        };
        assert_eq!(place(&[1, 2, 3], 30), Some(30));
        assert_eq!(place(&[1, 2], 30), Some(3));
        assert_eq!(place(&[1, 3], 30), Some(2));
        assert_eq!(place(&[], 4), Some(1));
        assert_eq!(place(&[1, 2, 3], 9), None);
    }

    #[test]
    fn what_is_dragged_goes_only_where_it_can_be() {
        let database = database();
        let can = |object, target| can_move_to(&database, id(object), id(target));
        assert!(can(2, 5) && can(3, 1) && can(30, 4) && can(30, 1));
        // Where it is already, into itself, below itself, the topmost group.
        assert!(!can(3, 2) && !can(2, 2) && !can(2, 4) && !can(1, 5) && !can(30, 3));
        assert!(!can(9, 1));
    }

    #[test]
    fn keys_move_through_the_tree() {
        let database = database();
        // 1, 2, 3, 4, 5, 10
        let rows = rows_of(&database, &[1, 2], NONE_EXPIRED);
        let step = |current, key| step(&rows, Some(current), key);
        assert_eq!(step(0, Step::Up), Outcome::Select(0));
        assert_eq!(step(5, Step::Down), Outcome::Select(5));
        assert_eq!(step(0, Step::PageDown(3)), Outcome::Select(3));
        assert_eq!(step(4, Step::PageUp(9)), Outcome::Select(0));
        assert_eq!(step(3, Step::Collapse), Outcome::Select(1));
        assert_eq!(step(1, Step::Collapse), Outcome::Toggle(1));
        assert_eq!(step(1, Step::Expand), Outcome::Select(2));
        assert_eq!(step(4, Step::Expand), Outcome::Toggle(4));
        // From an entry to its group, and no further into it.
        assert_eq!(step(5, Step::Collapse), Outcome::Select(0));
        assert_eq!(step(5, Step::Expand), Outcome::Select(5));
        assert_eq!(super::step(&rows, None, Step::Down), Outcome::Select(0));
    }

    #[test]
    fn the_topmost_group_is_open_at_first() {
        assert!(expanded_in_file(&database()).contains(&id(1)));
    }
}
