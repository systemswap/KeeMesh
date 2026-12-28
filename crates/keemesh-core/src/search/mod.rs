//! Searching a database (UI-25).
//!
//! [`search`] looks for a text, [`expired`] for entries whose time is over and
//! [`with_attachments`] for those with attachments (UI-16), and [`by_address`]
//! for the entries of a website (AF-02).

mod address;
mod filters;
mod fold;
mod found;
mod punycode;
mod query;
mod scan;

use std::collections::BTreeMap;

pub use address::{Host, by_address};
pub use filters::{expired, with_attachments};
pub use fold::fold;
pub use found::{Found, Match, Object};
pub use query::Query;

pub(crate) use scan::Scan;

use self::found::{Visited, Walk};
use crate::{
    error::Result,
    memory::push,
    model::{Database, Group, Uuid},
};

/// Looks for a text in entries and groups.
///
/// An entry is found by its title, user name, address and notes, by further
/// fields that are not protected, by its tags and those of the groups above
/// it, and by the name of its icon. A group is found by its name, its notes,
/// its own tags and the name of its icon. Every term of the query must be
/// contained in one of these texts; it does not have to be the same text for
/// all of them.
///
/// Passwords, protected further fields and keys of one-time codes are never
/// searched: a match would tell somebody who looks at the screen something
/// about a hidden value. Names of fields, attachments and earlier versions
/// are not searched either. Groups for which searching is switched off are
/// left out with everything in them, except for groups inside them for which
/// it is switched on again.
///
/// `icon_names` are the names of the built-in icons in the language of the
/// user, in the order of their numbers. An icon with an empty name is not
/// searched for. A term that excludes does not look at the names of icons:
/// nearly all entries have the same one, and all of them would be gone.
///
/// Nothing is found if the query is empty.
///
/// # Errors
///
/// [`crate::Error::OutOfMemory`].
pub fn search<'a>(database: &'a Database, query: &Query, icon_names: &[&str]) -> Result<Found<'a>> {
    let mut walk = Walk::new(database, None);
    if query.is_empty() {
        return Ok(walk.finish());
    }
    let icons = Icons::new(database, query, icon_names)?;
    let mut text = Scan::new(query);
    let mut buffer = Scan::new(query);
    let mut tags: Vec<Tags> = Vec::new();
    while let Some(visited) = walk.next()? {
        let Visited { group, .. } = visited;
        text.clear();
        text.add_group(group)?;
        let above = visited.parent.and_then(|parent| tags.get(parent));
        let group_tags = Tags::of(group, query, above, &mut text, &mut buffer)?;
        push(&mut tags, group_tags)?;
        if !visited.is_searched {
            continue;
        }
        let icon = icons.terms(group.custom_icon(), group.icon());
        if is_match(query, &text, icon, None) {
            walk.add(Object::Group(group), visited.parent)?;
        }
        let above = tags.last();
        for entry in &group.entries {
            text.clear();
            text.add_entry(&entry.current)?;
            let icon = icons.terms(entry.current.custom_icon(), entry.current.icon());
            if is_match(query, &text, icon, above) {
                walk.add(Object::Entry(entry), Some(visited.index))?;
            }
        }
    }
    Ok(walk.finish())
}

/// Which terms the tags of a group and of the groups above it contain.
struct Tags {
    contained: Vec<bool>,
    is_excluded: bool,
}

impl Tags {
    /// Adds the tags of the group to `text` as well, which holds its other
    /// texts. `tags` is only a buffer.
    fn of(
        group: &Group,
        query: &Query,
        above: Option<&Self>,
        text: &mut Scan<'_>,
        tags: &mut Scan<'_>,
    ) -> Result<Self> {
        tags.clear();
        for tag in group.tag_texts() {
            text.add(tag)?;
            tags.add(tag)?;
        }
        let rest = tags.rest();
        let mut contained = Vec::new();
        for index in 0..query.wanted.len() {
            let is_above = above.is_some_and(|above| above.has(index));
            push(&mut contained, is_above || tags.has_wanted(index, rest))?;
        }
        Ok(Self {
            contained,
            is_excluded: above.is_some_and(|above| above.is_excluded) || tags.has_excluded(rest),
        })
    }

    /// Whether they contain the wanted term with this number.
    fn has(&self, index: usize) -> bool {
        self.contained.get(index).copied().unwrap_or(false)
    }
}

/// Which wanted terms the names of the icons contain.
struct Icons {
    built_in: Vec<Vec<bool>>,
    custom: BTreeMap<Uuid, Vec<bool>>,
}

impl Icons {
    fn new(database: &Database, query: &Query, icon_names: &[&str]) -> Result<Self> {
        let mut scan = Scan::new(query);
        let mut contained = |name: &str| {
            scan.clear();
            scan.add(name)?;
            let rest = scan.rest();
            let mut contained = Vec::new();
            for index in 0..query.wanted.len() {
                push(&mut contained, scan.has_wanted(index, rest))?;
            }
            Ok(contained)
        };
        let mut built_in = Vec::new();
        for name in icon_names {
            push(&mut built_in, contained(name)?)?;
        }
        let mut custom = BTreeMap::new();
        for icon in database.meta.custom_icons.iter().flat_map(|all| &all.icons) {
            if let Some(uuid) = icon.uuid {
                let name = icon.name.as_ref().map_or("", |name| name.expose());
                custom.insert(uuid, contained(name)?);
            }
        }
        Ok(Self { built_in, custom })
    }

    /// The terms in the name of the icon that is shown.
    fn terms(&self, custom: Option<Uuid>, built_in: u32) -> &[bool] {
        let custom = custom.and_then(|uuid| self.custom.get(&uuid));
        let built_in = || self.built_in.get(usize::try_from(built_in).ok()?);
        custom.or_else(built_in).map_or(&[], Vec::as_slice)
    }
}

/// Whether the texts of an object, the name of its icon and the tags above it
/// contain what the query asks for. The name of the icon cannot exclude it.
fn is_match(query: &Query, text: &Scan<'_>, icon: &[bool], above: Option<&Tags>) -> bool {
    let rest = text.rest();
    if above.is_some_and(|above| above.is_excluded) || text.has_excluded(rest) {
        return false;
    }
    (0..query.wanted.len()).all(|index| {
        above.is_some_and(|above| above.has(index))
            || icon.get(index).copied().unwrap_or(false)
            || text.has_wanted(index, rest)
    })
}

#[cfg(test)]
mod tests;
