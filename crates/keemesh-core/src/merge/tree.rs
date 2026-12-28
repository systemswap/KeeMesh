//! Where the groups of the merged database are (SYNC-17, SYNC-17b).
//!
//! Every group goes where the newer move has put it. Two moves can exclude each
//! other: one device moves A into B, the other one B into A. Then the older one
//! is discarded.
//!
//! The moves are therefore made one after the other, the newest first. One that
//! would put a group into itself, or make the tree deeper than allowed, is left
//! out. The group then goes to the place that it has on the other side, when
//! its turn comes with the time of that place. If that is not possible either,
//! it goes into the topmost group.
//!
//! Of two moves of the same group in the same second, the one of the remote side
//! comes first. That is settled before any circle is, and between different
//! groups only the times and the identifiers count. So the sides make no other
//! difference.
//!
//! For each group the program only remembers the way to a group further up, with
//! the number of steps. A check takes the same time whatever the depth, and a
//! tree with many moves takes no longer than one without.

use std::collections::HashMap;

use super::{
    side::{Both, Side},
    versions::Location,
};
use crate::{
    edit::second_after,
    error::Result,
    memory::{collect, insert, out_of_memory, push},
    model::{Time, Uuid},
};

/// Where a group is, and whether a move was discarded for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Position {
    pub(super) location: Location,
    /// The side whose move was left out, although it was the newer one.
    pub(super) discarded: Option<Side>,
}

/// A group in the forest that is being built.
#[derive(Debug, Clone, Copy)]
struct Link {
    /// The number of a group further up, or its own one if it is not in
    /// another group yet.
    up: usize,
    /// How many levels further up.
    steps: u64,
    /// The newest move on the way there.
    newest: Option<Time>,
    /// How many levels there are from here down, if nothing is above.
    levels: u64,
}

/// Where a group is in the forest.
#[derive(Debug, Clone, Copy)]
struct Found {
    /// The group above which there is none yet.
    top: usize,
    steps: u64,
    newest: Option<Time>,
}

struct Forest(Vec<Link>);

impl Forest {
    fn new(count: usize) -> Result<Self> {
        let alone = |up| Link {
            up,
            steps: 0,
            newest: None,
            levels: 1,
        };
        collect((0..count).map(alone)).map(Self)
    }

    fn link(&self, group: usize) -> Link {
        let missing = Link {
            up: group,
            steps: 0,
            newest: None,
            levels: 1,
        };
        self.0.get(group).copied().unwrap_or(missing)
    }

    /// Follows the way up to its end and shortens it for the next time.
    fn find(&mut self, group: usize) -> Result<Found> {
        let mut way = Vec::new();
        let mut top = group;
        loop {
            let link = self.link(top);
            if link.up == top {
                break;
            }
            push(&mut way, top)?;
            top = link.up;
        }
        let mut found = Found {
            top,
            steps: 0,
            newest: None,
        };
        for group in way.into_iter().rev() {
            if let Some(link) = self.0.get_mut(group) {
                found.steps = found.steps.saturating_add(link.steps);
                found.newest = found.newest.max(link.newest);
                link.up = top;
                link.steps = found.steps;
                link.newest = found.newest;
            }
        }
        Ok(found)
    }

    /// Puts a group that is in no other one yet into another one.
    fn put(&mut self, group: usize, parent: Found, time: Option<Time>) {
        let own = self.link(group);
        let steps = parent.steps.saturating_add(1);
        if let Some(link) = self.0.get_mut(group) {
            link.up = parent.top;
            link.steps = steps;
            link.newest = parent.newest.max(time);
        }
        if let Some(top) = self.0.get_mut(parent.top) {
            top.levels = top.levels.max(steps.saturating_add(own.levels));
        }
    }
}

/// A place that one side has for a group.
struct Candidate<'l> {
    group: usize,
    uuid: Uuid,
    side: Side,
    location: &'l Location,
}

/// Finds the place of every group except the topmost one.
///
/// `groups` has the places of each group on both sides, the topmost group with
/// its identifier `root` included. `deepest` is the number of levels that are
/// allowed; neither side may have more.
///
/// # Errors
///
/// [`crate::Error::OutOfMemory`].
pub(super) fn place_groups(
    groups: &[(Uuid, Both<Option<Location>>)],
    root: Uuid,
    deepest: u64,
) -> Result<HashMap<Uuid, Position>> {
    let mut numbers: HashMap<Uuid, usize> = HashMap::new();
    let count = groups.len();
    numbers.try_reserve(count).map_err(out_of_memory)?;
    numbers.extend(groups.iter().map(|(uuid, _)| *uuid).zip(0..));
    let number = |location: &Location| {
        let parent = location.parent;
        parent.and_then(|parent| numbers.get(&parent).copied())
    };
    let mut forest = Forest::new(count)?;
    let mut positions: HashMap<Uuid, Position> = HashMap::new();
    let mut moves: Vec<Candidate<'_>> = Vec::new();

    // Places about which both sides agree, or that only one side knows. A way
    // that consists of them exists on one of the sides as a whole, so it leads
    // to the topmost group.
    for (group, (uuid, sides)) in groups.iter().enumerate() {
        if *uuid == root {
            continue;
        }
        let location = match (&sides.local, &sides.remote) {
            (Some(local), Some(remote)) if local.parent == remote.parent => {
                let places = Both { local, remote }.map(Location::clone);
                Location::newer(&places)
            }
            (Some(location), None) | (None, Some(location)) => location.clone(),
            (Some(local), Some(remote)) => {
                for (side, location) in [(Side::Local, local), (Side::Remote, remote)] {
                    let candidate = Candidate {
                        group,
                        uuid: *uuid,
                        side,
                        location,
                    };
                    push(&mut moves, candidate)?;
                }
                continue;
            }
            (None, None) => continue,
        };
        if let Some(parent) = number(&location) {
            let parent = forest.find(parent)?;
            forest.put(group, parent, location.time);
        }
        let position = Position {
            location,
            discarded: None,
        };
        insert(&mut positions, *uuid, position)?;
    }

    // The newest first and, of several with the same time, the one of the
    // group with the greater identifier.
    moves.sort_unstable_by(|left, right| {
        let key = |candidate: &Candidate<'_>| (candidate.location.time, candidate.uuid);
        let order = key(right).cmp(&key(left));
        order.then_with(|| right.side.cmp(&left.side))
    });
    let top = numbers.get(&root).copied();
    // The newest time that is involved in a move that was left out.
    let mut refused: HashMap<Uuid, (Side, Option<Time>)> = HashMap::new();
    for candidate in &moves {
        if positions.contains_key(&candidate.uuid) {
            continue;
        }
        let time = candidate.location.time;
        let Some(parent) = number(candidate.location) else {
            continue;
        };
        let parent = forest.find(parent)?;
        let levels = forest.link(candidate.group).levels;
        let levels = parent.steps.saturating_add(1).saturating_add(levels);
        // One level more will be above everything that is not in the topmost
        // group yet.
        let is_below_top = Some(parent.top) == top;
        let allowed = deepest.saturating_sub(u64::from(!is_below_top));
        if parent.top == candidate.group || levels > allowed {
            let newest = parent.newest.max(time);
            refused.try_reserve(1).map_err(out_of_memory)?;
            let refused = refused.entry(candidate.uuid);
            let (_, known) = refused.or_insert((candidate.side, None));
            *known = newest.max(*known);
            continue;
        }
        forest.put(candidate.group, parent, time);
        let location = candidate.location.clone();
        let position = after_refusal(location, refused.get(&candidate.uuid));
        insert(&mut positions, candidate.uuid, position)?;
    }
    // What fits nowhere.
    for candidate in &moves {
        if positions.contains_key(&candidate.uuid) {
            continue;
        }
        let location = Location {
            parent: Some(root),
            ..candidate.location.clone()
        };
        let position = after_refusal(location, refused.get(&candidate.uuid));
        insert(&mut positions, candidate.uuid, position)?;
    }
    Ok(positions)
}

/// The position of a group after a move was refused. It is newer than this move
/// and all those above the place to which it led, so that every other device and
/// program follows.
fn after_refusal(location: Location, refused: Option<&(Side, Option<Time>)>) -> Position {
    let Some((side, newest)) = refused else {
        return Position {
            location,
            discarded: None,
        };
    };
    let newest = location.time.max(*newest);
    let time = second_after(newest.unwrap_or(Time::from_seconds(0)));
    let location = Location {
        time: Some(time),
        changed: time.into(),
        ..location
    };
    Position {
        location,
        discarded: Some(*side),
    }
}
