//! Versions that are the same one, but not in the same form (SYNC-16).
//!
//! A version of one side and a version of the other one can come from the same
//! change although their contents are not the same: one of the files lacks what
//! `fuller` lists. Here both sides get the fuller form before they are compared.
//! For everything behind it they have the same version then, whether it is the
//! current one or an earlier one.
//!
//! Which versions belong together says their time and what is left without these
//! parts. That is certain only if each side has exactly one form of it. A side
//! that has two forms has them for a reason, and all of them stay.
//!
//! The same holds for two forms that differ in the custom icon as well, if each
//! side has exactly one form apart from the icon. A program has replaced the
//! reference to it without a new time then, as when an icon is deleted. Nothing
//! says which one is newer, so the one of the remote side counts. That does not
//! hold for the version that is the current one of the merged object: what the user
//! sees is decided by its checksum (SYNC-16a), and the other form goes into the
//! history. From then on one side has both, and each of them is a version of its
//! own.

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

/// What the forms of a version have in common.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Compared {
    WithIcon,
    WithoutIcon,
}

/// What there is on both sides of every second.
type Seconds<'v, V> = HashMap<Option<Time>, Both<Seen<'v, V>>>;

/// The forms of a version on one side. Two with the same checksum are one.
type Forms<'v, V> = Option<(Checksum, Seen<'v, V>)>;

/// The two forms of a version, found on each side by the key of its form there.
type Pairs<'v, V> = Both<HashMap<Key, Both<&'v V>>>;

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
    let filled = with_fuller_forms(object, Icon::Own, digester)?;
    let same = icons.with_same_references(&latest(object, [&filled]), digester)?;
    // A reference that is back has no attributes yet.
    let object = latest(object, [&same, &filled]);
    let last = with_fuller_forms(&object, Icon::OfRemote, digester)?;
    Ok(last.or(same).or(filled))
}

/// The first copies that there are, or the object itself.
fn latest<'c, T, const N: usize>(
    object: &Both<Option<&'c T>>,
    copies: [&'c Option<Both<Option<T>>>; N],
) -> Both<Option<&'c T>> {
    let latest = copies.into_iter().flatten().next();
    latest.map_or(*object, |copies| copies.as_ref().map(Option::as_ref))
}

/// Which icon the local form of a version gets if the remote one has another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Icon {
    Own,
    OfRemote,
}

/// An object with the fuller form of each version, or `None` if both sides can
/// stay as they are.
fn with_fuller_forms<T: HasIcons>(
    object: &Both<Option<&T>>,
    icon: Icon,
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
    let currents = object.map(|object| object.versions().next());
    let newest = currents.map(|current| current.and_then(changed));
    let newest = newest.into_iter().max().flatten();
    let is_earlier = |forms: &Both<&T::Version>| {
        let is_current = |side: Side| {
            let current = currents.get(side);
            current.is_some_and(|current| core::ptr::eq(current, *forms.get(side)))
        };
        let is_current = is_current(Side::Local) || is_current(Side::Remote);
        !is_current || changed(forms.remote) < newest
    };
    let mut copy = |side: Side| {
        let takes_icons = side == Side::Local && icon == Icon::OfRemote;
        let mut copy = object.get(side).copy()?;
        for version in copy.versions_mut() {
            if seconds.contains_key(&changed(version)) {
                let key = key(version, digester)?;
                if let Some(forms) = pairs.get(side).get(&key) {
                    version.fill(forms.get(side.other()), digester)?;
                    // The attributes of the same reference are filled like the others.
                    let is_other_icon = T::icon(version) != T::icon(forms.remote);
                    if takes_icons && is_other_icon && is_earlier(forms) {
                        version.take_icon(forms.remote)?;
                    }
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
    let mut all: HashMap<(Compared, Key), Both<Forms<'v, T::Version>>> = HashMap::new();
    for side in [Side::Local, Side::Remote] {
        for version in object.get(side).versions() {
            if !seconds.contains_key(&changed(version)) {
                continue;
            }
            let bare = version.bare()?;
            let keys = [
                (Compared::WithIcon, key(&bare, digester)?),
                (Compared::WithoutIcon, key_without_icon(&bare, digester)?),
            ];
            let checksum = version.checksum(digester)?;
            all.try_reserve(keys.len()).map_err(out_of_memory)?;
            for bare in keys {
                let forms = all.entry(bare).or_default().get_mut(side);
                match forms {
                    None => *forms = Some((checksum, Seen::One(version))),
                    Some((known, seen)) if *known != checksum => *seen = Seen::Several,
                    Some(_) => {}
                }
            }
        }
    }
    // A version that is the only one with its icon and the only one apart from the
    // icon has the same counterpart both times.
    let mut pairs = Pairs::default();
    for ((_, Key { time, .. }), forms) in all {
        let Both {
            local: Some((local_checksum, Seen::One(local))),
            remote: Some((remote_checksum, Seen::One(remote))),
        } = forms
        else {
            continue;
        };
        if local_checksum != remote_checksum && is_same_when_filled(local, remote, digester)? {
            let key = |checksum| Key { time, checksum };
            let forms = Both { local, remote };
            insert(&mut pairs.local, key(local_checksum), forms)?;
            insert(&mut pairs.remote, key(remote_checksum), forms)?;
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
