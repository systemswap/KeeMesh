//! Finds objects in the tree and says whether one fits at a place.

use crate::{
    error::{EditProblem, Error, Result},
    kdbx::{LimitKind, MAX_ELEMENT_DEPTH, check},
    model::{
        AutoType, CustomData, Database, Entry, EntryVersion, Group, Part, Times, Unknown, Uuid,
    },
};

/// The way to a group: its number in the group above it, for each group from
/// the topmost one down. The way to the topmost group is empty.
///
/// A way points to exactly one group even if a file has several with the same
/// identifier.
pub(super) type Way = [usize];

/// Where a group or an entry is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Place {
    /// The way to the group in which it is.
    pub(super) parent: Vec<usize>,
    /// Its number in the list of the groups or of the entries there.
    pub(super) index: usize,
}

impl Place {
    /// The way to the object itself, if it is a group.
    pub(super) fn way(&self) -> Vec<usize> {
        let mut way = self.parent.clone();
        way.push(self.index);
        way
    }
}

/// What an identifier belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Object {
    Topmost,
    Group(Place),
    Entry(Place),
}

/// Most groups inside each other that a change may lead to. The original does
/// not open a file with more (KDBX-12). Files of other programs can have more
/// and are read all the same, up to [`crate::xml::MAX_GROUP_DEPTH`].
const DEEPEST_GROUP: u64 = 127;

/// Elements of a document that are open around the topmost group.
const ELEMENTS_AROUND: u64 = 2;

pub(super) fn problem(problem: EditProblem) -> Error {
    Error::Edit(problem)
}

/// Calls `visit` for a group and every group in it with the way from the
/// first one, each before the groups in it. The depth of the tree costs no
/// stack.
pub(super) fn walk<'g>(root: &'g Group, mut visit: impl FnMut(&Way, &'g Group)) {
    let mut way = Vec::new();
    visit(&way, root);
    let mut open = vec![(root, 0usize)];
    while let Some((group, next)) = open.last_mut() {
        let group: &'g Group = group;
        if let Some(inner) = group.groups.get(*next) {
            way.push(*next);
            *next = next.saturating_add(1);
            visit(&way, inner);
            open.push((inner, 0));
        } else {
            open.pop();
            way.pop();
        }
    }
}

/// Looks for a group or an entry.
///
/// The whole tree is searched. If two objects have the same identifier, it is
/// not known which one the caller means, and a record of the deletion of one
/// would delete the other one in the next merge.
///
/// # Errors
///
/// [`EditProblem::UnknownObject`] and [`EditProblem::RepeatedIdentifier`].
pub(super) fn find(database: &Database, uuid: Uuid) -> Result<Object> {
    let mut found = None;
    let mut is_repeated = false;
    walk(&database.root, |way, group| {
        if group.uuid == uuid {
            let object = match way.split_last() {
                None => Object::Topmost,
                Some((index, parent)) => Object::Group(Place {
                    parent: parent.to_vec(),
                    index: *index,
                }),
            };
            is_repeated |= found.replace(object).is_some();
        }
        for (index, entry) in group.entries.iter().enumerate() {
            if entry.uuid() == uuid {
                let object = Object::Entry(Place {
                    parent: way.to_vec(),
                    index,
                });
                is_repeated |= found.replace(object).is_some();
            }
        }
    });
    match found {
        None => Err(problem(EditProblem::UnknownObject)),
        Some(_) if is_repeated => Err(problem(EditProblem::RepeatedIdentifier)),
        Some(object) => Ok(object),
    }
}

/// Whether an identifier belongs to an object of the database or to one that
/// was deleted. A new object with it could be taken for the deleted one in the
/// next merge.
pub(super) fn is_known(database: &Database, uuid: Uuid) -> bool {
    let deleted = database.deleted_objects.iter().flat_map(|all| &all.objects);
    !matches!(
        find(database, uuid),
        Err(Error::Edit(EditProblem::UnknownObject))
    ) || database.meta.custom_icon(uuid).is_some()
        || deleted.into_iter().any(|object| object.uuid == uuid)
}

/// The way to a group.
///
/// # Errors
///
/// Those of [`find`]. An identifier of an entry counts as unknown.
pub(super) fn find_group(database: &Database, uuid: Uuid) -> Result<Vec<usize>> {
    match find(database, uuid)? {
        Object::Topmost => Ok(Vec::new()),
        Object::Group(place) => Ok(place.way()),
        Object::Entry(_) => Err(problem(EditProblem::UnknownObject)),
    }
}

/// The place of an entry.
///
/// # Errors
///
/// Those of [`find`]. An identifier of a group counts as unknown.
pub(super) fn find_entry(database: &Database, uuid: Uuid) -> Result<Place> {
    match find(database, uuid)? {
        Object::Entry(place) => Ok(place),
        Object::Topmost | Object::Group(_) => Err(problem(EditProblem::UnknownObject)),
    }
}

/// The group at the end of a way.
///
/// # Errors
///
/// [`EditProblem::UnknownObject`] if the way leads nowhere.
pub(super) fn group_at<'g>(root: &'g Group, way: &Way) -> Result<&'g Group> {
    let mut group = root;
    for index in way {
        let inner = group.groups.get(*index);
        group = inner.ok_or(problem(EditProblem::UnknownObject))?;
    }
    Ok(group)
}

/// The group at the end of a way, to be changed.
///
/// # Errors
///
/// As [`group_at`].
pub(super) fn group_at_mut<'g>(root: &'g mut Group, way: &Way) -> Result<&'g mut Group> {
    let mut group = root;
    for index in way {
        let inner = group.groups.get_mut(*index);
        group = inner.ok_or(problem(EditProblem::UnknownObject))?;
    }
    Ok(group)
}

/// The entry at a place.
///
/// # Errors
///
/// [`EditProblem::UnknownObject`] if there is none.
pub(super) fn entry_at<'g>(root: &'g Group, place: &Place) -> Result<&'g Entry> {
    let entry = group_at(root, &place.parent)?.entries.get(place.index);
    entry.ok_or(problem(EditProblem::UnknownObject))
}

/// The entry at a place, to be changed.
///
/// # Errors
///
/// As [`entry_at`].
pub(super) fn entry_at_mut<'g>(root: &'g mut Group, place: &Place) -> Result<&'g mut Entry> {
    let group = group_at_mut(root, &place.parent)?;
    let entry = group.entries.get_mut(place.index);
    entry.ok_or(problem(EditProblem::UnknownObject))
}

/// How deep the group at the end of a way is. The topmost group has the
/// depth 1.
pub(super) fn depth_of(way: &Way) -> u64 {
    u64::try_from(way.len())
        .unwrap_or(u64::MAX)
        .saturating_add(1)
}

/// Checks that a group with everything in it can be at a depth. With more
/// groups inside each other the original could not open the file, with more
/// elements this program could not read it again.
///
/// `present_depth` is where the group is now, if it is in the tree. A group
/// that reaches too deep already can always be moved up.
///
/// # Errors
///
/// [`Error::LimitExceeded`].
pub(super) fn check_group_fits(
    group: &Group,
    depth: u64,
    present_depth: Option<u64>,
) -> Result<()> {
    let mut groups = depth;
    let mut elements = 0u64;
    walk(group, |way, inner| {
        let depth = depth.saturating_add(depth_of(way).saturating_sub(1));
        groups = groups.max(depth);
        elements = elements.max(depth.saturating_add(levels_in_group(inner)));
    });
    if present_depth.is_none_or(|present| depth > present) {
        check(LimitKind::GroupDepth, groups, DEEPEST_GROUP)?;
    }
    check_elements(elements)
}

/// Checks that the elements of a whole tree are not nested more deeply than
/// this program can read again.
///
/// # Errors
///
/// [`Error::LimitExceeded`].
pub(crate) fn check_elements_of(topmost: &Group) -> Result<()> {
    check_group_fits(topmost, 1, Some(1))
}

/// Checks that an entry can be in a group at this depth.
///
/// # Errors
///
/// [`Error::LimitExceeded`].
pub(super) fn check_entry_fits(entry: &Entry, group_depth: u64) -> Result<()> {
    check_elements(group_depth.saturating_add(levels_of_entry(entry)))
}

/// Checks that two versions can be in a group at this depth: one as the
/// current version of an entry and one in its history.
///
/// # Errors
///
/// [`Error::LimitExceeded`].
pub(super) fn check_versions_fit(
    current: &EntryVersion,
    earlier: &EntryVersion,
    group_depth: u64,
) -> Result<()> {
    let levels = levels_of_version(current).max(levels_of_version(earlier).saturating_add(2));
    check_elements(group_depth.saturating_add(levels))
}

fn check_elements(below_the_topmost: u64) -> Result<()> {
    let elements = below_the_topmost.saturating_add(ELEMENTS_AROUND);
    check(LimitKind::ElementDepth, elements, MAX_ELEMENT_DEPTH)
}

// How many elements of a document are inside each other. Only unknown content
// is counted, because the known elements alone never come near the limit.

fn levels_in_group(group: &Group) -> u64 {
    let entries = group.entries.iter().map(levels_of_entry);
    levels(&group.unknown)
        .max(levels_of_times(group.times.as_ref()))
        .max(levels_of_data(group.custom_data.as_ref()))
        .max(entries.max().unwrap_or(0))
}

/// The entry itself included.
fn levels_of_entry(entry: &Entry) -> u64 {
    let history = entry.history.as_ref().map_or(0, |history| {
        let versions = history.versions.iter().map(levels_of_version);
        levels(&history.unknown)
            .max(versions.max().unwrap_or(0))
            .saturating_add(2)
    });
    levels_of_version(&entry.current).max(history)
}

/// The element of the version included.
fn levels_of_version(version: &EntryVersion) -> u64 {
    let fields = version.fields.iter().map(|field| &field.unknown);
    let files = version.attachments.iter().map(|file| &file.unknown);
    let items = fields.chain(files).map(levels).max().unwrap_or(0);
    levels(&version.unknown)
        .max(items.saturating_add(1))
        .max(levels_of_times(version.times.as_ref()))
        .max(levels_of_auto_type(version.auto_type.as_ref()))
        .max(levels_of_data(version.custom_data.as_ref()))
        .saturating_add(1)
}

fn levels_of_times(times: Option<&Times>) -> u64 {
    times.map_or(0, |times| levels(&times.unknown).saturating_add(1))
}

fn levels_of_auto_type(auto_type: Option<&AutoType>) -> u64 {
    auto_type.map_or(0, |auto_type| {
        let associations = auto_type.associations.iter();
        let associations = associations.map(|association| levels(&association.unknown));
        levels(&auto_type.unknown)
            .max(associations.max().unwrap_or(0).saturating_add(1))
            .saturating_add(1)
    })
}

fn levels_of_data(data: Option<&CustomData>) -> u64 {
    data.map_or(0, |data| {
        let items = data.items.iter().map(|item| levels(&item.unknown));
        levels(&data.unknown)
            .max(items.max().unwrap_or(0).saturating_add(1))
            .saturating_add(1)
    })
}

fn levels(unknown: &Unknown) -> u64 {
    let mut open = 0u64;
    let mut most = 0u64;
    for part in unknown.content() {
        match part {
            Part::Open { .. } | Part::Reference { .. } => {
                open = open.saturating_add(1);
                most = most.max(open);
            }
            Part::Protected { .. } => most = most.max(open.saturating_add(1)),
            Part::Text(_) => {}
            Part::Close => open = open.saturating_sub(1),
        }
    }
    most
}
