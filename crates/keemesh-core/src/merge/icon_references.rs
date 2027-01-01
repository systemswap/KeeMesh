//! What refers to an icon that one side has deleted (SYNC-19a).
//!
//! A program that deletes an icon takes the references to it away or lets them
//! point to another icon, but the groups and entries keep their times: nobody
//! has changed them. On the device that does not know the deletion yet, the
//! same versions still refer to the icon. Compared as they are, every one of
//! them would look like a change on both sides. So the versions of both sides
//! get the same references before they are compared.

use std::collections::HashMap;

use super::{
    encoding::Digester,
    side::{Both, Side},
    versions::{Key, Versioned, changed},
};
use crate::{
    error::Result,
    memory::{insert, out_of_memory},
    model::{Entry, EntryVersion, Group, Uuid, Value},
};

/// Icons that one side has and the other one has deleted.
#[derive(Default)]
pub(super) struct Disputed(HashMap<Uuid, Dispute>);

#[derive(Debug, Clone, Copy)]
struct Dispute {
    /// The side that has the icon.
    owner: Side,
    stays: bool,
}

/// An object with everything in it that can refer to an icon.
pub(super) trait HasIcons: Sized {
    type Version: Versioned;

    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    fn copy(&self) -> Result<Self>;
    /// The current version comes first.
    fn versions(&self) -> impl Iterator<Item = &Self::Version>;
    /// The same ones in the same order.
    fn versions_mut(&mut self) -> impl Iterator<Item = &mut Self::Version>;
    fn icon(version: &Self::Version) -> Option<Uuid>;
}

impl HasIcons for Entry {
    type Version = EntryVersion;

    fn copy(&self) -> Result<Self> {
        self.copy_to_keep()
    }

    fn versions(&self) -> impl Iterator<Item = &EntryVersion> {
        self.versions()
    }

    fn versions_mut(&mut self) -> impl Iterator<Item = &mut EntryVersion> {
        let history = self.history.iter_mut();
        let earlier = history.flat_map(|history| &mut history.versions);
        core::iter::once(&mut self.current).chain(earlier)
    }

    fn icon(version: &EntryVersion) -> Option<Uuid> {
        version.custom_icon()
    }
}

/// Without what is in the group.
impl HasIcons for Group {
    type Version = Group;

    fn copy(&self) -> Result<Self> {
        self.copy_alone()
    }

    fn versions(&self) -> impl Iterator<Item = &Group> {
        core::iter::once(self)
    }

    fn versions_mut(&mut self) -> impl Iterator<Item = &mut Group> {
        core::iter::once(self)
    }

    fn icon(version: &Group) -> Option<Uuid> {
        version.custom_icon()
    }
}

/// The icon to which certain versions of an object refer. They are named by a key
/// that does not depend on the icon.
type References = HashMap<Key, Option<Uuid>>;

/// The icon that certain versions of an object get, with the side that refers to it.
type Common = HashMap<Key, (Option<Uuid>, Side)>;

impl Disputed {
    /// Notes an icon that only `owner` has. It stays, unless
    /// [`Disputed::remove`] is called for it.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub(super) fn insert(&mut self, icon: Uuid, owner: Side) -> Result<()> {
        let stays = true;
        insert(&mut self.0, icon, Dispute { owner, stays })?;
        Ok(())
    }

    /// Notes that an icon is gone.
    pub(super) fn remove(&mut self, icon: Uuid) {
        if let Some(dispute) = self.0.get_mut(&icon) {
            dispute.stays = false;
        }
    }

    fn get(&self, icon: Option<Uuid>) -> Option<Dispute> {
        self.0.get(&icon?).copied()
    }

    /// An object of both sides with the same references to the icons, or `None`
    /// if it can stay as it is.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub(super) fn with_same_references<T: HasIcons>(
        &self,
        object: &Both<Option<&T>>,
        digester: &mut Digester,
    ) -> Result<Option<Both<Option<T>>>> {
        let is_disputed = |version: &T::Version| self.get(T::icon(version)).is_some();
        let mut versions = object.into_iter().flatten().flat_map(T::versions);
        if self.0.is_empty() || !versions.any(is_disputed) {
            return Ok(None);
        }
        let mut common = Common::new();
        if let Both {
            local: Some(local),
            remote: Some(remote),
        } = object
        {
            let local = self.references(*local, digester)?;
            let remote = self.references(*remote, digester)?;
            for (key, icon) in local {
                let Some(other) = remote.get(&key) else {
                    continue;
                };
                let icons = Both {
                    local: icon,
                    remote: *other,
                };
                if let Some(common_icon) = self.common(&icons) {
                    let is_local = common_icon == icon;
                    let side = if is_local { Side::Local } else { Side::Remote };
                    insert(&mut common, key, (common_icon, side))?;
                }
            }
        }
        let mut copy = |side: Side| {
            let Some(object) = object.get(side) else {
                return Ok(None);
            };
            let mut copy = object.copy()?;
            for version in copy.versions_mut() {
                self.replace(version, side, &common, digester)?;
            }
            Ok(Some(copy))
        };
        Ok(Some(Both {
            local: copy(Side::Local)?,
            remote: copy(Side::Remote)?,
        }))
    }

    /// The icon of every version of an object. If several have the same key,
    /// the icon that the sides do not agree about counts, and one that stays
    /// more than one that is gone.
    fn references<T: HasIcons>(&self, object: &T, digester: &mut Digester) -> Result<References> {
        let rank = |icon: Option<Uuid>| (self.get(icon).map(|dispute| dispute.stays), icon);
        let mut references = References::new();
        for version in object.versions() {
            let key = key_without_icon(version, digester)?;
            let icon = T::icon(version);
            references.try_reserve(1).map_err(out_of_memory)?;
            let known = references.entry(key).or_insert(icon);
            if rank(icon) > rank(*known) {
                *known = icon;
            }
        }
        Ok(references)
    }

    /// The common reference of two versions that differ in nothing else. An
    /// icon that is gone gives way to what the other side has, and one that is
    /// back displaces it. `None` if neither of them is the reason why they
    /// differ.
    fn common(&self, icons: &Both<Option<Uuid>>) -> Option<Option<Uuid>> {
        if icons.is_same() {
            return None;
        }
        let state = icons.map(|icon| self.get(icon).map(|dispute| dispute.stays));
        match (state.local, state.remote) {
            (Some(true), Some(true)) => Some(icons.local.max(icons.remote)),
            (Some(true), _) | (None, Some(false)) => Some(icons.local),
            (_, Some(true)) | (Some(false), None) => Some(icons.remote),
            (Some(false), Some(false)) => Some(None),
            (None, None) => None,
        }
    }

    /// Gives a version of `side` the common reference if the deletion of an
    /// icon is the reason why it has another one: its own icon is gone, or this
    /// side has deleted the icon that the other one still uses.
    ///
    /// Every other version keeps its reference. An entry can have two versions
    /// that differ in nothing but the icon, and the one that has nothing to do
    /// with the deletion would be lost. That is also why it does not count if only this
    /// side itself still refers to the icon that it has deleted.
    fn replace<V: Versioned>(
        &self,
        version: &mut V,
        side: Side,
        common: &Common,
        digester: &mut Digester,
    ) -> Result<()> {
        let own = self.get(version.custom_icon_mut().get());
        let is_gone = own.is_some_and(|dispute| !dispute.stays);
        let common = common.get(&key_without_icon(version, digester)?).copied();
        let others = common.filter(|(_, user)| *user != side);
        let others = others.and_then(|(icon, _)| self.get(icon));
        let is_back = others.is_some_and(|dispute| dispute.stays && dispute.owner != side);
        if is_gone || is_back {
            let icon = common.and_then(|(icon, _)| icon);
            *version.custom_icon_mut() = icon.map_or(Value::Absent, Value::Known);
            version.tidy();
        }
        Ok(())
    }
}

/// The key of a version as if it had no custom icon.
pub(super) fn key_without_icon(version: &impl Versioned, digester: &mut Digester) -> Result<Key> {
    Ok(Key {
        time: changed(version),
        checksum: version.checksum_without_icon(digester)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        merge::{Log, merge},
        model::{
            Attribute, Attributes, CustomIcon, CustomIcons, Database, DeletedObject,
            DeletedObjects, Time, Times, Unknown,
        },
        xml::CUSTOM_ICON,
    };

    fn at(seconds: i64) -> Time {
        Time::from_seconds(seconds)
    }

    /// Attributes at the reference to an icon go with it. The device that has
    /// deleted the icon does not have them any more, and that is no change of
    /// the entry or the group.
    #[test]
    fn attributes_of_a_reference_make_no_other_version() {
        let icon = Uuid::from_bytes([90; 16]);
        let times = Times {
            last_modified: at(5).into(),
            ..Times::default()
        };
        let attribute = Attribute {
            name: "note".into(),
            value: "invented".into(),
        };
        let mut unknown = Unknown::default();
        let attributes = Attributes::new(vec![attribute]).unwrap();
        unknown
            .set_value_attributes(CUSTOM_ICON.into(), attributes)
            .unwrap();
        let mut entry = Entry {
            current: EntryVersion::with_uuid(Uuid::from_bytes([2; 16])),
            history: None,
        };
        entry.current.times = Some(times.clone());
        let mut root = Group::with_uuid(Uuid::from_bytes([1; 16]));
        root.times = Some(times);
        root.entries.push(entry);
        let mut remote = Database::new(root);
        let mut local = remote.clone();
        remote.deleted_objects = Some(DeletedObjects {
            objects: vec![DeletedObject {
                uuid: icon,
                deleted: at(9).into(),
                unknown: Unknown::default(),
            }],
            unknown: Unknown::default(),
        });
        local.meta.custom_icons = Some(CustomIcons {
            icons: vec![CustomIcon {
                uuid: Some(icon),
                last_modified: at(2).into(),
                ..CustomIcon::default()
            }],
            unknown: Unknown::default(),
        });
        local.root.custom_icon = icon.into();
        local.root.unknown = unknown.clone();
        let current = &mut local.root.entries[0].current;
        current.custom_icon = icon.into();
        current.unknown = unknown;
        for (one, other) in [(&local, &remote), (&remote, &local)] {
            let merged = merge(one, other).unwrap();
            assert_eq!(merged.log, Log::default());
            assert_eq!(merged.database.root, remote.root);
        }
    }
}
