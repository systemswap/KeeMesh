//! Whether a version of a side is in the result in a fuller form.
//!
//! A file can lack parts of a version although nobody has taken them away: what
//! an older version of the format has no place for, and what a program does not
//! know. The merge then takes the form that has them. So a version is there as
//! well if a version of the same second has everything of it and more of these
//! parts, and nothing else is different.
//!
//! That is only true if the side has exactly one form of the version. A side with
//! two forms must find both of them in the result.
//!
//! The icon counts here: two versions with other icons are two versions. But a
//! program that deletes an icon replaces the references to it and leaves the times
//! as they are, so nothing says which icon is right. An earlier version of the local
//! side can therefore also be there with the icon that the remote side has for it,
//! if each side has exactly one form apart from the icon.
//!
//! An object that came back after its deletion gets a later time (SYNC-18a). Its
//! current version is then compared as the newest one of both sides.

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
    model::{Attribute, Entry, EntryVersion, Part, Time, Unknown, Uuid, Value},
    secret::SharedText,
    xml::CUSTOM_ICON,
};

/// What tells versions from each other of which nothing counts that a file can
/// lack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Common {
    time: Option<Time>,
    bare: Checksum,
    icon: Icon,
}

/// What counts of the reference to the icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Icon {
    Any,
    Is(Option<Uuid>),
    /// It is one that a side has deleted. The reference can be another one in the
    /// result.
    Deleted,
}

/// The form in which a side has a version.
#[derive(Clone, Copy, Default)]
enum Form<'v> {
    #[default]
    None,
    One(Checksum, &'v EntryVersion),
    Several,
}

/// The forms that both sides have of the same version.
type Forms<'v> = HashMap<Common, Both<Form<'v>>>;

/// The versions of the result that can be another form, each form once in the
/// history. The current version can be one of them with other marks for protection,
/// which the checksum does not show.
#[derive(Default)]
struct Found<'v> {
    known: HashSet<(Common, Checksum, bool)>,
    versions: HashMap<Common, Vec<&'v EntryVersion>>,
}

impl<'d> Proof<'_, 'd> {
    /// Whether all of these versions of a side are in the merged entry in a fuller
    /// form.
    pub(super) fn are_in_fuller_form(
        &mut self,
        side: Side,
        missing: &[&EntryVersion],
        merged: &Entry,
    ) -> Result<bool> {
        let forms = self.forms(missing, merged)?;
        let found = self.found(missing, merged)?;
        let mut checked = HashSet::new();
        for own in missing {
            let common = self.common(own)?;
            if !add(&mut checked, (common, self.form(own)?))? {
                continue;
            }
            let any = Common {
                icon: Icon::Any,
                ..common
            };
            if has_several(&forms, &common, side) && has_several(&forms, &any, side) {
                return Ok(false);
            }
            // The icon of the current version is what the user sees. It stays, or
            // it is lost in a conflict and in the history.
            let both = one_form_each(&forms, &any);
            let other = both.filter(|both| side == Side::Local && !self.is_newest(both, own.uuid));
            let other = other.map(|both| both.remote);
            let deleted = Common {
                icon: Icon::Deleted,
                ..common
            };
            let places = if other.is_some() || common == deleted {
                [Some(any), None]
            } else {
                let sides = [Side::Local, Side::Remote];
                let is_one = !sides
                    .iter()
                    .any(|side| has_several(&forms, &deleted, *side));
                [Some(common), is_one.then_some(deleted)]
            };
            let mut is_there = false;
            for place in places.iter().flatten() {
                for version in found.versions.get(place).into_iter().flatten() {
                    is_there = is_there || self.is_fuller_form(version, own, other)?;
                }
            }
            if !is_there {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether the other side has a version of an entry as well, but one of the
    /// two lacks something or has another icon.
    pub(super) fn is_on_both_sides(
        &mut self,
        side: Side,
        own: &EntryVersion,
        entry: &Entry,
    ) -> Result<bool> {
        let forms = self.forms(&[own], entry)?;
        let common = self.common(own)?;
        let with = |icon: Icon| Common { icon, ..common };
        let has_other = |icon: Icon| {
            let forms = forms.get(&with(icon));
            forms.is_some_and(|forms| !matches!(forms.get(side.other()), Form::None))
        };
        Ok(one_form_each(&forms, &with(Icon::Any)).is_some()
            || has_other(common.icon)
            || has_other(Icon::Deleted)
            || common.icon == Icon::Deleted && has_other(Icon::Any))
    }

    /// The forms of all versions of an entry from the seconds of some of them.
    fn forms(&mut self, versions: &[&EntryVersion], entry: &Entry) -> Result<Forms<'d>> {
        let times = seconds_of(versions)?;
        let mut all = Forms::new();
        for side in [Side::Local, Side::Remote] {
            let entry = self.sides.get(side).entries.get(&entry.uuid());
            for version in entry.iter().flat_map(|entry| entry.object.versions()) {
                if !times.contains(&changed(version)) {
                    continue;
                }
                let checksum = self.form(version)?;
                for common in self.commons(version)? {
                    all.try_reserve(1).map_err(out_of_memory)?;
                    let form = all.entry(common).or_default().get_mut(side);
                    *form = match *form {
                        Form::None => Form::One(checksum, version),
                        Form::One(known, first) if known == checksum => Form::One(known, first),
                        Form::One(..) | Form::Several => Form::Several,
                    };
                }
            }
        }
        Ok(all)
    }

    /// The versions of the merged entry from the seconds of some others.
    fn found<'v>(&mut self, versions: &[&EntryVersion], merged: &'v Entry) -> Result<Found<'v>> {
        let times = seconds_of(versions)?;
        let mut found = Found::default();
        for version in merged.versions() {
            let time = self.time_on_a_side(version, merged);
            let is_current = core::ptr::eq(version, &merged.current);
            if !times.contains(&time) {
                continue;
            }
            for common in self.commons(version)? {
                let common = Common { time, ..common };
                let form = if common.icon == Icon::Deleted {
                    self.form(version)?
                } else {
                    version.checksum(self.digester)?
                };
                if add(&mut found.known, (common, form, is_current))? {
                    found.versions.try_reserve(1).map_err(out_of_memory)?;
                    push(found.versions.entry(common).or_default(), version)?;
                }
            }
        }
        Ok(found)
    }

    /// The time of a version of the merged entry, as it was before it may have got a
    /// later one because the entry came back.
    fn time_on_a_side(&self, version: &EntryVersion, merged: &Entry) -> Option<Time> {
        let time = changed(version);
        let uuid = merged.uuid();
        let sides = [&self.sides.local, &self.sides.remote];
        let currents = sides.iter().filter_map(|side| side.entries.get(&uuid));
        let newest = currents.map(|entry| changed(&entry.object.current)).max();
        let is_current = core::ptr::eq(version, &merged.current);
        let came_back = sides.iter().any(|side| side.records.contains_key(&uuid));
        match newest {
            Some(newest) if is_current && came_back && time > newest => newest,
            _ => time,
        }
    }

    /// What a version has in common with its other forms.
    fn common(&mut self, version: &EntryVersion) -> Result<Common> {
        let bare = without_parts(content_of(version, false)?)?;
        let icon = version.custom_icon();
        let is_deleted = icon.is_some_and(|icon| self.is_icon_deleted(icon));
        Ok(Common {
            time: changed(version),
            bare: bare.checksum(self.digester)?,
            icon: if is_deleted {
                Icon::Deleted
            } else {
                Icon::Is(icon)
            },
        })
    }

    /// The same once with the icon and once without it.
    fn commons(&mut self, version: &EntryVersion) -> Result<[Common; 2]> {
        let common = self.common(version)?;
        let icon = Icon::Any;
        Ok([common, Common { icon, ..common }])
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

    /// Whether one of these versions is the current one of its side and the other
    /// side has no newer one.
    fn is_newest(&self, both: &Both<&EntryVersion>, entry: Uuid) -> bool {
        let currents = self.sides.as_ref().map(|side| {
            let entry = side.entries.get(&entry);
            entry.map(|entry| &entry.object.current)
        });
        let is_current = |side: Side| {
            let current = currents.get(side);
            current.is_some_and(|current| core::ptr::eq(current, *both.get(side)))
        };
        let times = currents.into_iter().flatten().map(changed);
        (is_current(Side::Local) || is_current(Side::Remote))
            && Some(changed(both.remote)) >= times.max()
    }

    /// Whether `merged` has everything that a version of a side has. Its icon can
    /// be that of `other` instead.
    fn is_fuller_form(
        &self,
        merged: &EntryVersion,
        own: &EntryVersion,
        other: Option<&EntryVersion>,
    ) -> Result<bool> {
        let has_icon_of = |version| self.has_icon_of(merged, version);
        if !has_icon_of(own) && !other.is_some_and(has_icon_of) {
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

    fn has_icon_of(&self, merged: &EntryVersion, own: &EntryVersion) -> bool {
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

fn has_several(forms: &Forms<'_>, common: &Common, side: Side) -> bool {
    let forms = forms.get(common);
    forms.is_some_and(|forms| matches!(forms.get(side), Form::Several))
}

/// The version as both sides have it, if each of them has one form of it.
fn one_form_each<'v>(forms: &Forms<'v>, common: &Common) -> Option<Both<&'v EntryVersion>> {
    let forms = forms.get(common)?;
    match (forms.local, forms.remote) {
        (Form::One(_, local), Form::One(_, remote)) => Some(Both { local, remote }),
        _ => None,
    }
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
