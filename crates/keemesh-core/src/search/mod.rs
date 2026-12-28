//! Searching a database (UI-25).
//!
//! [`search`] looks for a text, [`expired`] for entries whose time is over
//! (UI-16), and [`by_address`] for the entries of a website (AF-02).

mod address;
mod expired;
mod fold;
mod found;
mod punycode;
mod query;

use std::collections::BTreeMap;

pub use address::{Host, by_address};
pub use expired::expired;
pub use found::{Found, Match, Object};
pub use query::Query;

use self::{
    fold::fold_into,
    found::{Visited, Walk},
};
use crate::{
    error::Result,
    memory::push,
    model::{Database, EntryVersion, Field, Group, Uuid, field_name},
    secret::{SecretBytes, SecretText},
    totp,
};

/// Stands between the texts of an object, so that no term is found across the
/// border of two. No text of a file can contain it.
const BORDER: &[u8] = b"\0";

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
    let icons = Icons::new(database, icon_names)?;
    let mut text = Folded::default();
    let mut tags: Vec<Tags> = Vec::new();
    while let Some(visited) = walk.next()? {
        let Visited { group, .. } = visited;
        text.clear();
        text.add_group(group)?;
        let above = visited.parent.and_then(|parent| tags.get(parent));
        let group_tags = Tags::of(group, query, above, &mut text)?;
        push(&mut tags, group_tags)?;
        if !visited.is_searched {
            continue;
        }
        let icon = icons.name(group.custom_icon(), group.icon());
        if text.matches(query, icon, None) {
            walk.add(Object::Group(group), visited.parent)?;
        }
        let above = tags.last();
        for entry in &group.entries {
            text.clear();
            text.add_entry(&entry.current)?;
            let icon = icons.name(entry.current.custom_icon(), entry.current.icon());
            if text.matches(query, icon, above) {
                walk.add(Object::Entry(entry), Some(visited.index))?;
            }
        }
    }
    Ok(walk.finish())
}

/// The folded texts of a group or an entry.
///
/// The buffer is used again for the next one, and what it held is
/// overwritten: titles and notes are nothing that should stay in memory.
#[derive(Default)]
pub(crate) struct Folded(SecretBytes);

impl Folded {
    /// Forgets the texts.
    pub(crate) fn clear(&mut self) {
        self.0.truncate(0);
    }

    /// Adds a text.
    pub(crate) fn add(&mut self, text: &str) -> Result<()> {
        if !text.is_empty() {
            fold_into(&mut self.0, text)?;
            self.0.extend(BORDER)?;
        }
        Ok(())
    }

    /// Adds all fields that are not standard fields, protected or not.
    pub(crate) fn add_further_fields(&mut self, version: &EntryVersion) -> Result<()> {
        let is_further = |field: &&Field| !field_name::STANDARD.contains(&field.name.expose());
        let mut fields = version.fields.iter().filter(is_further);
        fields.try_for_each(|field| self.add(field.value.expose()))
    }

    /// Length of the texts in bytes.
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether the texts contain what the query asks for.
    pub(crate) fn contains(&self, query: &Query) -> bool {
        let text = self.text();
        let contains = |term: &SecretText| text.contains(term.expose());
        query.wanted.iter().all(contains) && !query.excluded.iter().any(contains)
    }

    fn add_group(&mut self, group: &Group) -> Result<()> {
        self.add(group.name())?;
        self.add(group.notes.as_ref().map_or("", |notes| notes.expose()))
    }

    fn add_entry(&mut self, version: &EntryVersion) -> Result<()> {
        for field in &version.fields {
            let name = field.name.expose();
            let is_searched = if field_name::STANDARD.contains(&name) {
                name != field_name::PASSWORD
            } else {
                !field.protected && !totp::is_secret_field(name)
            };
            if is_searched {
                self.add(field.value.expose())?;
            }
        }
        version.tags().into_iter().try_for_each(|tag| self.add(tag))
    }

    fn text(&self) -> &str {
        // The parts are texts, so all of them together are one.
        core::str::from_utf8(self.0.expose()).unwrap_or_default()
    }

    fn matches(&self, query: &Query, icon: &str, above: Option<&Tags>) -> bool {
        let text = self.text();
        let is_excluded = above.is_some_and(|above| above.is_excluded);
        if is_excluded
            || query
                .excluded
                .iter()
                .any(|term| text.contains(term.expose()))
        {
            return false;
        }
        let mut terms = query.wanted.iter().enumerate();
        terms.all(|(index, term)| {
            let term = term.expose();
            let is_above = above.and_then(|above| above.contained.get(index));
            is_above.is_some_and(|is_above| *is_above) || text.contains(term) || icon.contains(term)
        })
    }
}

/// Which terms the tags of a group and of the groups above it contain.
struct Tags {
    contained: Vec<bool>,
    is_excluded: bool,
}

impl Tags {
    /// Adds the tags of the group to `text` as well, which holds its other
    /// texts.
    fn of(group: &Group, query: &Query, above: Option<&Self>, text: &mut Folded) -> Result<Self> {
        let start = text.0.len();
        for tag in group.tags() {
            text.add(tag)?;
        }
        let tags = text.text().get(start..).unwrap_or_default();
        let mut contained = Vec::new();
        for (index, term) in query.wanted.iter().enumerate() {
            let is_above = above.and_then(|above| above.contained.get(index));
            let is_above = is_above.is_some_and(|is_above| *is_above);
            push(&mut contained, is_above || tags.contains(term.expose()))?;
        }
        let excludes = |term: &SecretText| tags.contains(term.expose());
        Ok(Self {
            contained,
            is_excluded: above.is_some_and(|above| above.is_excluded)
                || query.excluded.iter().any(excludes),
        })
    }
}

/// The folded names of all icons.
struct Icons {
    built_in: Vec<SecretText>,
    custom: BTreeMap<Uuid, SecretText>,
}

impl Icons {
    fn new(database: &Database, icon_names: &[&str]) -> Result<Self> {
        let fold = |name: &str| {
            let mut folded = SecretBytes::new();
            fold_into(&mut folded, name)?;
            Ok(SecretText::from_utf8(folded).unwrap_or_default())
        };
        let custom = database.meta.custom_icons.iter();
        let custom = custom.flat_map(|icons| &icons.icons);
        let custom = custom.filter_map(|icon| {
            let uuid = icon.uuid?;
            let name = icon.name.as_ref().map_or("", |name| name.expose());
            Some(fold(name).map(|name| (uuid, name)))
        });
        Ok(Self {
            built_in: icon_names
                .iter()
                .map(|name| fold(name))
                .collect::<Result<_>>()?,
            custom: custom.collect::<Result<_>>()?,
        })
    }

    /// The name of the icon that is shown: the custom one, or the built-in
    /// one if there is none or the database does not contain it.
    fn name(&self, custom: Option<Uuid>, built_in: u32) -> &str {
        let custom = custom.and_then(|uuid| self.custom.get(&uuid));
        let built_in = || self.built_in.get(usize::try_from(built_in).ok()?);
        custom.or_else(built_in).map_or("", SecretText::expose)
    }
}

#[cfg(test)]
mod tests;
