//! What a search found, and the walk through the groups that all searches
//! share.

use crate::{
    error::Result,
    memory::push,
    model::{Database, Entry, Group, Inheritable, Uuid},
};

/// The groups and entries that a search found, in the order of the tree: a
/// group, its entries, then the groups in it.
#[derive(Debug, Clone, Default)]
pub struct Found<'a> {
    matches: Vec<Match<'a>>,
    places: Vec<Place<'a>>,
}

/// A group or an entry that a search found.
#[derive(Debug, Clone, Copy)]
pub struct Match<'a> {
    /// The group or entry.
    pub object: Object<'a>,
    /// The group that contains it.
    parent: Option<usize>,
}

/// A group or an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Object<'a> {
    /// A group.
    Group(&'a Group),
    /// An entry.
    Entry(&'a Entry),
}

/// A group that the walk has visited.
#[derive(Debug, Clone, Copy)]
struct Place<'a> {
    group: &'a Group,
    parent: Option<usize>,
    is_searched: bool,
}

impl<'a> Found<'a> {
    /// What was found.
    #[must_use]
    pub fn matches(&self) -> &[Match<'a>] {
        &self.matches
    }

    /// The groups that contain a match, beginning with the topmost one of the
    /// database. The list is empty for the topmost group itself.
    ///
    /// `found` must come from this result.
    #[must_use]
    pub fn path(&self, found: &Match<'a>) -> Vec<&'a Group> {
        let mut path = Vec::new();
        let mut next = found.parent;
        while let Some(place) = next.and_then(|index| self.places.get(index)) {
            path.push(place.group);
            next = place.parent;
        }
        path.reverse();
        path
    }
}

/// Visits all groups and collects what is found.
pub(super) struct Walk<'a> {
    found: Found<'a>,
    open: Vec<(&'a Group, Option<usize>)>,
    left_out: Option<Uuid>,
}

/// The group that the walk is at.
#[derive(Clone, Copy)]
pub(super) struct Visited<'a> {
    pub(super) group: &'a Group,
    /// Number of the group in the order of the walk.
    pub(super) index: usize,
    /// Number of the group that contains it.
    pub(super) parent: Option<usize>,
    /// Whether searching is switched on for the group, by itself or by a
    /// group above it.
    pub(super) is_searched: bool,
}

impl<'a> Walk<'a> {
    /// A walk that does not enter the group `left_out`. The topmost group is
    /// always visited.
    pub(super) fn new(database: &'a Database, left_out: Option<Uuid>) -> Self {
        Self {
            found: Found::default(),
            open: vec![(&database.root, None)],
            left_out,
        }
    }

    /// The next group.
    pub(super) fn next(&mut self) -> Result<Option<Visited<'a>>> {
        let Some((group, parent)) = self.open.pop() else {
            return Ok(None);
        };
        let above = parent.and_then(|parent| self.found.places.get(parent));
        let is_searched = match group.searching_enabled.get_or(Inheritable::Inherit) {
            Inheritable::Yes => true,
            Inheritable::No => false,
            Inheritable::Inherit => above.is_none_or(|above| above.is_searched),
        };
        let index = self.found.places.len();
        push(
            &mut self.found.places,
            Place {
                group,
                parent,
                is_searched,
            },
        )?;
        for inner in group.groups.iter().rev() {
            if self.left_out != Some(inner.uuid) {
                push(&mut self.open, (inner, Some(index)))?;
            }
        }
        Ok(Some(Visited {
            group,
            index,
            parent,
            is_searched,
        }))
    }

    /// Adds a match in the group with this number.
    pub(super) fn add(&mut self, object: Object<'a>, parent: Option<usize>) -> Result<()> {
        push(&mut self.found.matches, Match { object, parent })
    }

    /// What was found.
    pub(super) fn finish(self) -> Found<'a> {
        self.found
    }
}
