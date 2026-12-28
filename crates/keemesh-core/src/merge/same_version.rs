//! Versions that are the same one, but not in the same form (SYNC-16).
//!
//! A version of one side and a version of the other one can come from the same
//! change although their contents are not the same: one of the files lacks what
//! `fuller` lists. Here both sides get the fuller form before they are compared.
//! For everything behind it they have the same version then, whether it is the
//! current one or an earlier one.
//!
//! Which versions belong together says their time and what is left without these
//! parts and without the custom icon. That is certain only if each side has
//! exactly one form of it. A side that has two forms has them for a reason, and
//! all of them stay.

use std::collections::HashMap;

use super::{
    Checksum,
    encoding::Digester,
    icon_references::{Disputed, HasIcons, key_without_icon},
    side::{Both, Side},
    versions::{Key, Versioned, changed, key},
};
use crate::{
    error::Result,
    memory::{insert, out_of_memory},
    model::Time,
};

/// What there is of something on one side.
#[derive(Default)]
enum Seen<'v, V> {
    #[default]
    Nothing,
    One(&'v V),
    Several,
}

/// What there is on both sides of every second.
type Seconds<'v, V> = HashMap<Option<Time>, Both<Seen<'v, V>>>;

/// The forms of a version on one side. Two with the same checksum are one.
type Forms<'v, V> = Option<(Checksum, Seen<'v, V>)>;

/// Both forms of a version, each one found by its key on the side that has it.
/// The value is the form of the other side.
type Pairs<'v, V> = Both<HashMap<Key, &'v V>>;

/// An object of both sides in which the same version has the same form, or `None`
/// if both can stay as they are.
///
/// # Errors
///
/// [`crate::Error::OutOfMemory`].
pub(super) fn with_common_forms<T: HasIcons>(
    object: &Both<Option<&T>>,
    icons: &Disputed,
    digester: &mut Digester,
) -> Result<Option<Both<Option<T>>>> {
    let filled = with_fuller_forms(object, digester)?;
    let filled_object = match &filled {
        Some(filled) => filled.as_ref().map(Option::as_ref),
        None => *object,
    };
    let Some(same) = icons.with_same_references(&filled_object, digester)? else {
        return Ok(filled);
    };
    // A reference that is back has no attributes yet.
    let object = same.as_ref().map(Option::as_ref);
    let filled = with_fuller_forms(&object, digester)?;
    Ok(Some(filled.unwrap_or(same)))
}

/// An object with the fuller form of each version, or `None` if both sides can
/// stay as they are.
fn with_fuller_forms<T: HasIcons>(
    object: &Both<Option<&T>>,
    digester: &mut Digester,
) -> Result<Option<Both<Option<T>>>> {
    let (Some(local), Some(remote)) = (object.local, object.remote) else {
        return Ok(None);
    };
    let object = Both { local, remote };
    let seconds = seconds_with_other_parts(&object)?;
    if seconds.is_empty() {
        return Ok(None);
    }
    let pairs = pairs(&object, &seconds, digester)?;
    if pairs.local.is_empty() {
        return Ok(None);
    }
    let mut copy = |side: Side| {
        let mut copy = object.get(side).copy()?;
        for version in copy.versions_mut() {
            if seconds.contains_key(&changed(version)) {
                let key = key(version, digester)?;
                if let Some(other) = pairs.get(side).get(&key) {
                    version.fill(other, digester)?;
                }
            }
        }
        Ok(Some(copy))
    };
    Ok(Some(Both {
        local: copy(Side::Local)?,
        remote: copy(Side::Remote)?,
    }))
}

/// The times at which both sides have versions that can be the same one in two
/// forms. Mostly there are none, and no checksum has to be computed.
fn seconds_with_other_parts<'v, T: HasIcons>(
    object: &Both<&'v T>,
) -> Result<Seconds<'v, T::Version>> {
    let mut seconds = Seconds::new();
    for side in [Side::Local, Side::Remote] {
        for version in object.get(side).versions() {
            seconds.try_reserve(1).map_err(out_of_memory)?;
            let seen = seconds.entry(changed(version)).or_default().get_mut(side);
            *seen = match seen {
                Seen::Nothing => Seen::One(version),
                Seen::One(_) | Seen::Several => Seen::Several,
            };
        }
    }
    seconds.retain(|_, seen| match (&seen.local, &seen.remote) {
        (Seen::Nothing, _) | (_, Seen::Nothing) => false,
        (Seen::One(local), Seen::One(remote)) => !local.has_same_parts(remote),
        (Seen::Several, _) | (_, Seen::Several) => true,
    });
    Ok(seconds)
}

fn pairs<'v, T: HasIcons, S>(
    object: &Both<&'v T>,
    seconds: &HashMap<Option<Time>, S>,
    digester: &mut Digester,
) -> Result<Pairs<'v, T::Version>> {
    let mut all: HashMap<Key, Both<Forms<'v, T::Version>>> = HashMap::new();
    for side in [Side::Local, Side::Remote] {
        for version in object.get(side).versions() {
            if !seconds.contains_key(&changed(version)) {
                continue;
            }
            let bare = key_without_icon(&version.bare()?, digester)?;
            let checksum = version.checksum(digester)?;
            all.try_reserve(1).map_err(out_of_memory)?;
            let forms = all.entry(bare).or_default().get_mut(side);
            match forms {
                None => *forms = Some((checksum, Seen::One(version))),
                Some((known, seen)) if *known != checksum => *seen = Seen::Several,
                Some(_) => {}
            }
        }
    }
    let mut pairs = Pairs::default();
    for (Key { time, .. }, forms) in all {
        let Both {
            local: Some((local_checksum, Seen::One(local))),
            remote: Some((remote_checksum, Seen::One(remote))),
        } = forms
        else {
            continue;
        };
        if local_checksum != remote_checksum && is_same_when_filled(local, remote, digester)? {
            let key = |checksum| Key { time, checksum };
            insert(&mut pairs.local, key(local_checksum), remote)?;
            insert(&mut pairs.remote, key(remote_checksum), local)?;
        }
    }
    Ok(pairs)
}

/// Whether two versions differ in nothing but what a file can lack and in the
/// reference to the icon.
fn is_same_when_filled<V: Versioned>(one: &V, other: &V, digester: &mut Digester) -> Result<bool> {
    let mut filled = |own: &V, other: &V| {
        let mut own = own.copy()?;
        own.fill(other, digester)?;
        own.checksum_without_icon(digester)
    };
    Ok(filled(one, other)? == filled(other, one)?)
}
