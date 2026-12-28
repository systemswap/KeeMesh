//! Unites what this program does not know, at a place that both versions of the
//! database have (KDBX-05).
//!
//! What is unknown inside a group or an entry is part of its content and goes
//! where the object goes. The settings of the database, the document and the
//! lists in it exist on both sides. Their unknown elements are matched by
//! their names, because nothing else is known about them.

use std::collections::HashMap;

use super::{
    Checksum,
    encoding::Digester,
    lists::{numbered, unite_lists},
    side::{Both, Side},
};
use crate::{
    error::Result,
    memory::{collect, out_of_memory, push},
    model::{Attribute, Attributes, Part, Unknown},
    xml::VALUE,
};

/// Whose element counts if both sides have a different one with the same name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Priority {
    /// The one of this side, because its settings are newer.
    Side(Side),
    /// The one with the greater checksum, because the sides are equally new.
    Checksum,
}

impl Priority {
    pub(super) fn choose<T: Ord>(self, values: &Both<T>) -> Side {
        match self {
            Priority::Side(side) => side,
            Priority::Checksum => values.greater(),
        }
    }
}

/// An unknown element with everything in it, or a text between two of them.
struct Element<'u> {
    /// `None` for a text.
    name: Option<&'u str>,
    parts: &'u [Part],
    checksum: Checksum,
}

/// Unites unknown content.
///
/// An element or attribute that only one side has is taken. If both have one with
/// the same name, `priority` says which one counts. If one side has several with the
/// same name, they are a list, and all different ones are taken.
///
/// Texts beside the elements mean nothing in any known file. All those of one
/// side are taken together: if the texts of both sides were joined, they would
/// grow with every merge.
pub(super) fn unite<'u>(
    unknown: &Both<&'u Unknown>,
    priority: Priority,
    digester: &mut Digester,
) -> Result<Unknown> {
    if unknown.is_same() || unknown.remote.is_empty() {
        return unknown.local.copy();
    }
    if unknown.local.is_empty() {
        return unknown.remote.copy();
    }
    let mut united = Unknown::default();
    let attributes = unite_attributes(&unknown.map(Unknown::attributes), priority)?;
    for attribute in attributes {
        united.add_attribute(attribute.clone())?;
    }
    let values = |unknown: &'u Unknown, side: Side| {
        let values = unknown.all_value_attributes().map(|(value, attributes)| {
            let mut both: Both<&[Attribute]> = Both::default();
            *both.get_mut(side) = attributes;
            (value.expose(), (value, both))
        });
        collect(values)
    };
    let values = Both {
        local: values(unknown.local, Side::Local)?,
        remote: values(unknown.remote, Side::Remote)?,
    };
    let values = unite_lists(values, |_, both| {
        let (value, Both { local, .. }) = both.local;
        let (_, Both { remote, .. }) = both.remote;
        Ok((value, Both { local, remote }))
    })?;
    for (value, attributes) in values {
        let attributes = unite_attributes(&attributes, priority)?;
        let attributes = Attributes::new(collect(attributes.into_iter().cloned())?)?;
        united.set_value_attributes(value.clone(), attributes)?;
    }
    for part in unite_content(unknown, priority, digester)? {
        united.add_content(part.copy()?)?;
    }
    united.settle()?;
    Ok(united)
}

/// All attributes of both sides, each name once.
fn unite_attributes<'u>(
    attributes: &Both<&'u [Attribute]>,
    priority: Priority,
) -> Result<Vec<&'u Attribute>> {
    let named = |own: &'u Attribute| (own.name.expose(), own);
    let attributes = attributes.try_map(|attributes| collect(attributes.iter().map(named)))?;
    unite_lists(attributes, |_, both| Ok(*both.get(priority.choose(&both))))
}

/// How an element is found on the other side: by its name, or by its content
/// if there are several with this name. A text has no name.
type Key<'u> = (Option<&'u str>, Option<Checksum>);

fn unite_content<'u>(
    unknown: &Both<&'u Unknown>,
    priority: Priority,
    digester: &mut Digester,
) -> Result<Vec<&'u Part>> {
    let mut elements = unknown.try_map(|unknown| split(unknown.content(), digester))?;
    let texts = elements.as_ref().try_map(|elements| {
        let texts = elements.iter().filter(|element| element.name.is_none());
        collect(texts.map(|text| text.checksum))
    })?;
    if !texts.local.is_empty() && !texts.remote.is_empty() && !texts.is_same() {
        let without = match priority.choose(&texts) {
            Side::Local => &mut elements.remote,
            Side::Remote => &mut elements.local,
        };
        without.retain(|element| element.name.is_some());
    }
    let mut counts: HashMap<Option<&str>, Both<usize>> = HashMap::new();
    for element in &elements.local {
        counts.try_reserve(1).map_err(out_of_memory)?;
        let count = &mut counts.entry(element.name).or_default().local;
        *count = count.saturating_add(1);
    }
    for element in &elements.remote {
        counts.try_reserve(1).map_err(out_of_memory)?;
        let count = &mut counts.entry(element.name).or_default().remote;
        *count = count.saturating_add(1);
    }
    let is_list = |name: Option<&str>| {
        let counts = counts.get(&name);
        counts.is_some_and(|counts| counts.local > 1 || counts.remote > 1)
    };
    let keyed = elements.try_map(|elements| {
        numbered(elements.into_iter().map(|element| {
            let checksum = is_list(element.name).then_some(element.checksum);
            let key: Key<'u> = (element.name, checksum);
            (key, element)
        }))
    })?;
    let united = unite_lists(keyed, |_, both| {
        let side = priority.choose(&both.as_ref().map(|element| element.checksum));
        Ok(match side {
            Side::Local => both.local,
            Side::Remote => both.remote,
        })
    })?;
    collect(united.iter().flat_map(|element| element.parts))
}

/// The elements and texts of unknown content that are not inside another
/// element.
fn split<'u>(content: &'u [Part], digester: &mut Digester) -> Result<Vec<Element<'u>>> {
    let mut elements = Vec::new();
    let mut start = 0usize;
    let mut depth = 0usize;
    for (index, part) in content.iter().enumerate() {
        match part {
            Part::Open { .. } | Part::Reference { .. } => depth = depth.saturating_add(1),
            Part::Close => depth = depth.saturating_sub(1),
            Part::Text(_) | Part::Protected { .. } => {}
        }
        if depth > 0 {
            continue;
        }
        let end = index.saturating_add(1);
        let parts = content.get(start..end).unwrap_or(&[]);
        start = end;
        let name = match parts.first() {
            Some(Part::Open { name, .. } | Part::Protected { name, .. }) => Some(name.expose()),
            Some(Part::Reference { .. }) => Some(VALUE),
            Some(Part::Text(_) | Part::Close) | None => None,
        };
        let checksum = digester.parts(parts)?;
        let element = Element {
            name,
            parts,
            checksum,
        };
        push(&mut elements, element)?;
    }
    Ok(elements)
}
