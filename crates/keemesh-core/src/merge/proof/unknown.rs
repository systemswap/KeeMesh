//! What this program does not know, in the result and on the sides.

use std::collections::{HashMap, HashSet};

use crate::{
    error::Result,
    memory::{add, collect, out_of_memory},
    merge::side::{Both, Side},
    model::{Attribute, Part, Unknown},
    xml::VALUE,
};

/// Whether unknown content is the one of both sides together (KDBX-05).
///
/// Every attribute and every element of both is there, at least with its name. If
/// each side has it once, nothing says which of the two contents is right, so it can
/// have either of them, but no other one. If a side has several elements with a name,
/// they are a list, and each one is there as it is.
///
/// What is not checked: texts between the elements, which mean nothing, and the
/// attributes of values that this program knows, which go where the value goes.
pub(super) fn is_united(merged: &Unknown, sides: &Both<&Unknown>) -> Result<bool> {
    if sides.as_ref().into_iter().all(|own| *own == merged) {
        return Ok(true);
    }
    let attributes = merged.attributes();
    let has_name = |own: &Attribute| {
        let place = attributes.binary_search_by(|other| other.name.cmp(&own.name));
        place.is_ok()
    };
    let is_on_a_side = |own: &Attribute| {
        let mut sides = sides.as_ref().into_iter();
        sides.any(|side| side.attributes().binary_search(own).is_ok())
    };
    let mut all = sides.as_ref().into_iter().flat_map(|own| own.attributes());
    if !all.all(has_name) || !attributes.iter().all(is_on_a_side) {
        return Ok(false);
    }

    let merged = elements(merged.content())?;
    let sides = sides.try_map(|own| elements(own.content()))?;
    let mut names = HashSet::new();
    for name in merged.iter().filter_map(|element| name_of(element)) {
        add(&mut names, name)?;
    }
    let mut counts: HashMap<&str, Both<usize>> = HashMap::new();
    for side in [Side::Local, Side::Remote] {
        for name in sides
            .get(side)
            .iter()
            .filter_map(|element| name_of(element))
        {
            counts.try_reserve(1).map_err(out_of_memory)?;
            let count = counts.entry(name).or_default().get_mut(side);
            *count = count.saturating_add(1);
        }
    }
    let is_list = |name: &str| {
        let counts = counts.get(name);
        counts.is_some_and(|counts| counts.local > 1 || counts.remote > 1)
    };
    let mut all = sides.as_ref().into_iter().flatten();
    let is_there = all.all(|element| match name_of(element) {
        Some(name) if is_list(name) => merged.binary_search(element).is_ok(),
        Some(name) => names.contains(name),
        None => true,
    });
    let mut named = { merged }
        .into_iter()
        .filter(|element| name_of(element).is_some());
    let has_no_other = named.all(|element| {
        let mut sides = sides.as_ref().into_iter();
        sides.any(|side| side.binary_search(&element).is_ok())
    });
    Ok(is_there && has_no_other)
}

/// The name of an element, or `None` for a text.
fn name_of<'u>(element: &&'u [Part]) -> Option<&'u str> {
    match element.first()? {
        Part::Open { name, .. } | Part::Protected { name, .. } => Some(name.expose()),
        Part::Reference { .. } => Some(VALUE),
        Part::Text(_) | Part::Close => None,
    }
}

/// Whether unknown content has everything of another one exactly as it is there.
pub(super) fn has_unknown_of(merged: &Unknown, own: &Unknown) -> Result<bool> {
    if !has_attributes(merged.attributes(), own.attributes()) {
        return Ok(false);
    }
    for (value, attributes) in own.all_value_attributes() {
        if !has_attributes(merged.value_attributes(value.expose()), attributes) {
            return Ok(false);
        }
    }
    // Both sorted, so one walk along them finds every element.
    let mut others = elements(merged.content())?.into_iter().peekable();
    for element in elements(own.content())? {
        while others.next_if(|other| *other < element).is_some() {}
        if others.next_if_eq(&element).is_none() {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Attributes are in the order of their names.
pub(super) fn has_attributes(merged: &[Attribute], own: &[Attribute]) -> bool {
    let mut others = merged.iter().peekable();
    own.iter().all(|own| {
        while others.next_if(|other| *other < own).is_some() {}
        others.next_if_eq(&own).is_some()
    })
}

/// The elements and texts that are not inside another element, sorted.
fn elements(content: &[Part]) -> Result<Vec<&[Part]>> {
    let mut depth = 0u64;
    let elements = content.split_inclusive(|part| {
        match part {
            Part::Open { .. } | Part::Reference { .. } => depth = depth.saturating_add(1),
            Part::Close => depth = depth.saturating_sub(1),
            Part::Text(_) | Part::Protected { .. } => {}
        }
        depth == 0
    });
    let mut elements = collect(elements)?;
    elements.sort_unstable();
    Ok(elements)
}
