//! Whether every group and icon of the result has the properties of a side, and
//! whether every object is where a side has it.
//!
//! The version of an entry that does not count goes into the history. Groups, icons and
//! places have no history: what does not count is gone. So it must be certain that it is
//! not the newer one. If both sides have changed the same object in the same second,
//! nothing says which one is right, and the result can have either of them.
//!
//! Which one it is has to be true for the object as a whole. Only what a file can lack
//! although nobody has taken it away is there as well if the other side alone has it.

use std::collections::HashSet;

use super::{Proof, unknown::is_united};
use crate::{
    error::Result,
    merge::{
        side::{Both, Placed, Side},
        versions::{Versioned, changed},
    },
    model::{CustomIcon, Entry, Group, Inheritable, NOTHING, Time, Unknown, Uuid, Value},
    secret::SharedText,
};

/// What a change changes in a group, apart from the reference to a custom icon and from
/// what a file can lack.
#[derive(PartialEq)]
struct Properties<'g> {
    texts: [Option<&'g SharedText>; 3],
    icon: &'g Value<u32>,
    inherited: [&'g Value<Inheritable>; 2],
    created: &'g Value<Time>,
    expiry: &'g Value<Time>,
    expires: &'g Value<bool>,
}

impl<'g> Properties<'g> {
    fn of(group: &'g Group) -> Self {
        let times = group.times.as_ref();
        Self {
            texts: [
                group.name.as_ref(),
                group.notes.as_ref(),
                group.default_auto_type_sequence.as_ref(),
            ],
            icon: &group.icon,
            inherited: [&group.auto_type_enabled, &group.searching_enabled],
            created: times.map_or(&Value::Absent, |times| &times.created),
            expiry: times.map_or(&Value::Absent, |times| &times.expiry),
            expires: times.map_or(&Value::Absent, |times| &times.expires),
        }
    }
}

/// The sides whose version of something can count: both, unless one of them certainly
/// has an older one. A version without a time can be of any time.
pub(super) fn not_older<T: Copy>(
    versions: Both<Option<T>>,
    time: impl Fn(T) -> Option<Time>,
) -> Both<Option<T>> {
    let times = versions.map(|version| version.and_then(&time));
    let is_older = |side: Side| {
        let (own, other) = (times.get(side), times.get(side.other()));
        own.is_some() && own < other
    };
    Both {
        local: versions.local.filter(|_| !is_older(Side::Local)),
        remote: versions.remote.filter(|_| !is_older(Side::Remote)),
    }
}

/// Whether the result has a time that is at least as new as on both sides.
pub(super) fn is_newest(merged: Option<Time>, times: Both<Option<Time>>) -> bool {
    times.into_iter().all(|own| own <= merged)
}

impl Proof<'_, '_> {
    /// Whether every group has the properties of a side.
    pub(super) fn has_groups_of_a_side(&self) -> Result<bool> {
        for (uuid, merged) in &self.merged.groups {
            let groups = self.sides.as_ref();
            let groups = groups.map(|side| side.groups.get(uuid).map(|group| group.object));
            let times = groups.map(|group| group.and_then(changed));
            let can_count = not_older(groups, changed);
            let mut is_there = false;
            for side in [Side::Local, Side::Remote] {
                if let Some(own) = *can_count.get(side) {
                    // With the same time, the result has also what only the other side has.
                    let other = groups.get(side.other()).filter(|_| times.is_same());
                    is_there = is_there || self.is_group_of(merged.object, own, other)?;
                }
            }
            if !is_there || !is_newest(changed(merged.object), times) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether a group of the result is the one of a side. `other` is the one of the other
    /// side if it can have parts that this one lacks.
    fn is_group_of(&self, merged: &Group, own: &Group, other: Option<&Group>) -> Result<bool> {
        if Properties::of(merged) != Properties::of(own) || !self.has_icon_of_group(merged, own) {
            return Ok(false);
        }
        let mut tags = own.tags()?;
        if let Some(other) = other.filter(|_| tags.is_empty()) {
            tags = other.tags()?;
        }
        if merged.tags()? != tags {
            return Ok(false);
        }
        let data = [merged, own].map(|group| {
            let items = group.custom_data.iter().flat_map(|data| &data.items);
            items.map(|item| (&item.key, &item.value))
        });
        let [data, own_data] = data;
        if !data.eq(own_data) {
            return Ok(false);
        }
        let places: [fn(&Group) -> &Unknown; 3] = [
            |group| &group.unknown,
            |group| {
                group
                    .times
                    .as_ref()
                    .map_or(&NOTHING, |times| &times.unknown)
            },
            |group| {
                group
                    .custom_data
                    .as_ref()
                    .map_or(&NOTHING, |data| &data.unknown)
            },
        ];
        for unknown in places {
            let sides = Both {
                local: unknown(own),
                remote: unknown(other.unwrap_or(own)),
            };
            if !is_united(unknown(merged), &sides)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The reference to an icon that one side has deleted can be another one or gone
    /// (SYNC-19a).
    fn has_icon_of_group(&self, merged: &Group, own: &Group) -> bool {
        let icons = [merged, own].map(Group::custom_icon);
        let mut all = icons.into_iter().flatten();
        icons[0] == icons[1] || all.any(|icon| self.is_icon_deleted(icon))
    }

    /// Whether every icon has the image and the name of a side.
    pub(super) fn has_icons_of_a_side(&self) -> Result<bool> {
        for (uuid, merged) in &self.merged.icons {
            let icons = self.sides.as_ref();
            let icons = icons.map(|side| side.icons.get(uuid).copied());
            let times = icons.map(|icon| icon.and_then(|icon| icon.last_modified.get()));
            let can_count = not_older(icons, |icon| icon.last_modified.get());
            let (is_exact, is_filled) = match Parts::of(&icons) {
                Parts::Own => (true, false),
                Parts::Both => (false, true),
                Parts::Any => (true, true),
            };
            let mut is_there = false;
            for side in [Side::Local, Side::Remote] {
                if let Some(own) = *can_count.get(side) {
                    let other = *icons.get(side.other());
                    is_there = is_there
                        || is_exact && is_icon_of(merged, own, None)?
                        || is_filled && is_icon_of(merged, own, other)?;
                }
            }
            if !is_there || !is_newest(merged.last_modified.get(), times) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether every group and entry is where the side with the newer move has it. The log
    /// names the groups for which that is not possible: two moves can exclude each other,
    /// or the tree would be too deep (SYNC-17b).
    pub(super) fn is_everything_in_place(&self, discarded: &HashSet<Uuid>) -> bool {
        let root = Some(self.merged.database.root.uuid);
        let groups = self.merged.groups.iter().all(|(uuid, merged)| {
            let places = self.sides.as_ref().map(|side| side.groups.get(uuid));
            let places = places.map(|group| group.map(|group| Place::of(group.object, group)));
            let merged = Place::of(merged.object, merged);
            merged.is_of_a_side(&places)
                || discarded.contains(uuid) && merged.is_after_all(&places, root)
        });
        let entries = self.merged.entries.iter().all(|(uuid, merged)| {
            let places = self.sides.as_ref().map(|side| side.entries.get(uuid));
            let place = |entry: &Placed<'_, Entry>| Place::of(&entry.object.current, entry);
            place(merged).is_of_a_side(&places.map(|entry| entry.map(place)))
        });
        groups && entries
    }
}

/// Where an object is and since when.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Place {
    moved: Option<Time>,
    parent: Option<Uuid>,
}

impl Place {
    fn of<T>(version: &impl Versioned, placed: &Placed<'_, T>) -> Self {
        Self {
            moved: moved(version),
            parent: placed.parent,
        }
    }

    fn is_not_older(self, places: &Both<Option<Self>>) -> bool {
        let mut times = places.into_iter().flatten().map(|place| place.moved);
        times.all(|time| time <= self.moved)
    }

    /// Whether a side has the object there since this time, and no side since a later one.
    fn is_of_a_side(self, places: &Both<Option<Self>>) -> bool {
        self.is_not_older(places) && places.into_iter().flatten().any(|place| place == self)
    }

    /// Whether the object is at any place of a side or in the topmost group, and no side has
    /// moved it later.
    fn is_after_all(self, places: &Both<Option<Self>>, root: Option<Uuid>) -> bool {
        let parents = places.into_iter().flatten().map(|place| place.parent);
        self.is_not_older(places) && parents.chain([root]).any(|parent| parent == self.parent)
    }
}

/// When an object was moved to where it is.
fn moved(version: &impl Versioned) -> Option<Time> {
    version.times()?.location_changed.get()
}

/// Whose parts an icon has in the result, of those that a file can lack.
enum Parts {
    /// Those of the side whose image it has.
    Own,
    /// It also has what that side lacks and the other one has.
    Both,
    /// One of these two. Both sides have something unknown, and it does not show here
    /// whether it fits together.
    Any,
}

impl Parts {
    /// A program that does not know the name of an icon does not know its time either. So
    /// two icons can also be the same one if only one of them has a time, unless the images
    /// or the names are different. A text that is no time is not the same as none.
    fn of(icons: &Both<Option<&CustomIcon>>) -> Self {
        let (Some(local), Some(remote)) = (icons.local, icons.remote) else {
            return Self::Own;
        };
        let times = [local, remote].map(|icon| &icon.last_modified);
        if times[0].get() == times[1].get() {
            return Self::Both;
        }
        let lacks_time = times.into_iter().any(Value::is_absent);
        let names = [local, remote].map(name_of);
        let is_same_name = names[0] == names[1] || names.contains(&None);
        if !lacks_time || local.data != remote.data || !is_same_name {
            Self::Own
        } else if local.unknown == remote.unknown
            || local.unknown.is_empty()
            || remote.unknown.is_empty()
        {
            Self::Both
        } else {
            Self::Any
        }
    }
}

/// An empty name is none.
fn name_of(icon: &CustomIcon) -> Option<&SharedText> {
    icon.name.as_ref().filter(|name| !name.is_empty())
}

/// Whether an icon of the result is the one of a side. `other` is the one of the other side
/// if it can have parts that this one lacks.
fn is_icon_of(merged: &CustomIcon, own: &CustomIcon, other: Option<&CustomIcon>) -> Result<bool> {
    let name = name_of(own).or_else(|| name_of(other?));
    let sides = Both {
        local: &own.unknown,
        remote: other.map_or(&own.unknown, |other| &other.unknown),
    };
    Ok(merged.data == own.data && name_of(merged) == name && is_united(&merged.unknown, &sides)?)
}
