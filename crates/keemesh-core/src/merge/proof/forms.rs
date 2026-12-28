//! Whether a version of a side is in the result in a fuller form.
//!
//! A file can lack parts of a version although nobody has taken them away: what
//! an older version of the format has no place for, and what a program does not
//! know. The merge then takes the form that has them. So a version is there as
//! well if a version of the same second has everything of it and more of these
//! parts, and nothing else is different.
//!
//! That is only true if each side has exactly one form of the version. A side
//! with two forms must find both of them in the result.

use std::collections::{HashMap, HashSet};

use super::{Proof, content_of};
use crate::{
    edit::is_same_content,
    error::Result,
    memory::{add, collect, out_of_memory, push},
    merge::{
        Checksum,
        side::{Both, Side},
        versions::{Versioned, changed},
    },
    model::{Attribute, Entry, EntryVersion, Part, Time, Unknown, Value},
    secret::SharedText,
    xml::CUSTOM_ICON,
};

/// What tells versions from each other of which nothing counts that a file can
/// lack, and not the icon either.
type Common = (Option<Time>, Checksum);

/// The form in which a side has a version.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Form {
    #[default]
    None,
    One(Checksum),
    Several,
}

/// The forms that both sides have of the same version.
type Forms = Both<Form>;

impl Proof<'_, '_> {
    /// Whether all of these versions of a side are in the merged entry in a fuller
    /// form.
    pub(super) fn are_in_fuller_form(
        &mut self,
        side: Side,
        missing: &[&EntryVersion],
        merged: &Entry,
    ) -> Result<bool> {
        let forms = self.forms(missing, merged)?;
        let times = seconds_of(missing)?;
        let mut found: HashMap<Common, Vec<&EntryVersion>> = HashMap::new();
        for version in merged.versions() {
            if times.contains(&changed(version)) {
                found.try_reserve(1).map_err(out_of_memory)?;
                push(found.entry(self.common(version)?).or_default(), version)?;
            }
        }
        for own in missing {
            let common = self.common(own)?;
            if !has_one_form_each(&forms, &common) {
                return Ok(false);
            }
            let mut is_there = false;
            for version in found.get(&common).into_iter().flatten() {
                is_there = is_there || self.is_fuller_form(side, version, own)?;
            }
            if !is_there {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether the other side has a version of an entry as well, but one of the
    /// two lacks something. There is only one form of it on each side, so it is
    /// the same version.
    pub(super) fn is_on_both_sides(&mut self, own: &EntryVersion, entry: &Entry) -> Result<bool> {
        let forms = self.forms(&[own], entry)?;
        Ok(has_one_form_each(&forms, &self.common(own)?))
    }

    /// The forms of all versions of an entry from the seconds of some of them.
    fn forms(
        &mut self,
        versions: &[&EntryVersion],
        entry: &Entry,
    ) -> Result<HashMap<Common, Forms>> {
        let times = seconds_of(versions)?;
        let mut all: HashMap<Common, Forms> = HashMap::new();
        for side in [Side::Local, Side::Remote] {
            let entry = self.sides.get(side).entries.get(&entry.uuid());
            for version in entry.iter().flat_map(|entry| entry.object.versions()) {
                if !times.contains(&changed(version)) {
                    continue;
                }
                let checksum = self.form(version)?;
                all.try_reserve(1).map_err(out_of_memory)?;
                let forms = all.entry(self.common(version)?).or_default();
                let form = forms.get_mut(side);
                *form = match *form {
                    Form::None => Form::One(checksum),
                    Form::One(known) if known == checksum => Form::One(known),
                    Form::One(_) | Form::Several => Form::Several,
                };
            }
        }
        Ok(all)
    }

    fn common(&mut self, version: &EntryVersion) -> Result<Common> {
        let bare = without_parts(content_of(version, false)?)?;
        Ok((changed(version), bare.checksum(self.digester)?))
    }

    /// The content without an icon that one side has deleted: what refers to it
    /// can have got another one or none (SYNC-19a), and that is no form of its own.
    fn form(&mut self, version: &EntryVersion) -> Result<Checksum> {
        let is_deleted = |icon| self.is_icon_deleted(icon);
        if version.custom_icon().is_some_and(is_deleted) {
            version.checksum_without_icon(self.digester)
        } else {
            version.checksum(self.digester)
        }
    }

    /// Whether `merged` has everything that a version of a side has.
    fn is_fuller_form(
        &self,
        side: Side,
        merged: &EntryVersion,
        own: &EntryVersion,
    ) -> Result<bool> {
        if !self.has_icon_of(side, merged, own) {
            return Ok(false);
        }
        let mut with_marks = merged.copy_to_keep()?;
        with_marks.join_marks(own)?;
        if with_marks != *merged {
            return Ok(false);
        }
        let (merged, own) = (content_of(merged, false)?, content_of(own, false)?);
        Ok(has_parts_of(&merged, &own)?
            && is_same_content(&without_parts(merged)?, &without_parts(own)?)?)
    }

    fn has_icon_of(&self, _side: Side, merged: &EntryVersion, own: &EntryVersion) -> bool {
        let icons = [merged, own].map(EntryVersion::custom_icon);
        let is_disputed = |icon: &Option<_>| icon.is_some_and(|icon| self.is_icon_deleted(icon));
        let attributes = [merged, own].map(|own| own.unknown.value_attributes(CUSTOM_ICON));
        icons.iter().any(is_disputed)
            || icons[0] == icons[1] && has_attributes(attributes[0], attributes[1])
    }
}

fn seconds_of(versions: &[&EntryVersion]) -> Result<HashSet<Option<Time>>> {
    let mut times = HashSet::new();
    for version in versions {
        add(&mut times, changed(*version))?;
    }
    Ok(times)
}

fn has_one_form_each(forms: &HashMap<Common, Forms>, common: &Common) -> bool {
    let is_one = |form: &Form| matches!(form, Form::One(_));
    let forms = forms.get(common);
    forms.is_some_and(|forms| is_one(&forms.local) && is_one(&forms.remote))
}

/// The version without anything that a file can lack.
fn without_parts(mut version: EntryVersion) -> Result<EntryVersion> {
    version.quality_check = Value::Absent;
    let data = version.custom_data.iter_mut();
    for item in data.flat_map(|data| &mut data.items) {
        item.last_modified = Value::Absent;
    }
    version.change_unknown(&mut |unknown| {
        *unknown = Unknown::default();
        Ok(())
    })?;
    Ok(version)
}

/// Whether a version has all of these parts that another one has.
fn has_parts_of(merged: &EntryVersion, own: &EntryVersion) -> Result<bool> {
    if merged.is_quality_checked() && !own.is_quality_checked() {
        return Ok(false);
    }
    let mut known = HashMap::new();
    for (place, unknown, time) in places(merged)? {
        known.try_reserve(1).map_err(out_of_memory)?;
        known.insert(place, (unknown, time));
    }
    for (place, unknown, time) in places(own)? {
        if unknown.is_empty() && time.is_none() {
            continue;
        }
        let is_there = match known.get(&place) {
            Some((other, other_time)) => {
                (time.is_none() || time == *other_time) && has_unknown_of(other, unknown)?
            }
            None => false,
        };
        if !is_there {
            return Ok(false);
        }
    }
    Ok(true)
}

/// A place at which a version can have unknown content: what it is, its name, and
/// a number if there are several.
type Place<'v> = (&'static str, &'v str, usize);

/// All places with what is unknown there and, for an item of the custom data,
/// the time.
type Places<'v> = Vec<(Place<'v>, &'v Unknown, Option<&'v Value<Time>>)>;

fn places(version: &EntryVersion) -> Result<Places<'_>> {
    let mut places = Places::new();
    let mut numbers: HashMap<(&'static str, &str), usize> = HashMap::new();
    let mut add = |kind, name, unknown, time: Option<_>| {
        numbers.try_reserve(1).map_err(out_of_memory)?;
        let number = numbers.entry((kind, name)).or_default();
        push(&mut places, ((kind, name, *number), unknown, time))?;
        *number = number.saturating_add(1);
        Ok::<_, crate::Error>(())
    };
    add("version", "", &version.unknown, None)?;
    if let Some(times) = &version.times {
        add("times", "", &times.unknown, None)?;
    }
    for field in &version.fields {
        add("field", field.name.expose(), &field.unknown, None)?;
    }
    for file in &version.attachments {
        add("file", file.name.expose(), &file.unknown, None)?;
    }
    if let Some(auto_type) = &version.auto_type {
        add("auto-type", "", &auto_type.unknown, None)?;
        for association in &auto_type.associations {
            add("association", "", &association.unknown, None)?;
        }
    }
    if let Some(data) = &version.custom_data {
        add("data", "", &data.unknown, None)?;
        for item in &data.items {
            let name = item.key.as_ref().map_or("", SharedText::expose);
            let time = Some(&item.last_modified).filter(|time| !time.is_absent());
            add("item", name, &item.unknown, time)?;
        }
    }
    Ok(places)
}

fn has_unknown_of(merged: &Unknown, own: &Unknown) -> Result<bool> {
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
fn has_attributes(merged: &[Attribute], own: &[Attribute]) -> bool {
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
