//! Which of two versions of the same object is the current one, and what of
//! the other one goes into it.

use super::{
    checksum::{Checksum, sorted},
    encoding::Digester,
    fuller::{
        attributes, bare_group, bare_version, fill_group, fill_previous, fill_version,
        has_same_parts, has_same_parts_of_group,
    },
    side::{Both, Side},
};
use crate::{
    error::Result,
    memory::collect,
    model::{EntryVersion, Group, Time, Times, Uuid, Value},
    xml::{CUSTOM_ICON, forget_absent_values, forget_absent_values_of_group},
};

/// What tells the versions of an object from each other. Two versions are the
/// same if both the time of the last change and the content are the same.
///
/// The greater one is the current version of an entry: the one with the newer time
/// and, of two with the same time, the one with the greater checksum (SYNC-16,
/// SYNC-16a). A version without a time is older than every one with a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct Key {
    pub(super) time: Option<Time>,
    pub(super) checksum: Checksum,
}

/// An object whose content has versions.
pub(super) trait Versioned: Ord + Sized {
    /// A copy without the objects in it.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    fn copy(&self) -> Result<Self>;
    /// The checksum of the content.
    fn checksum(&self, digester: &mut Digester) -> Result<Checksum>;
    /// The checksum of the content as if there were no custom icon.
    fn checksum_without_icon(&self, digester: &mut Digester) -> Result<Checksum>;
    fn times(&self) -> Option<&Times>;
    fn times_mut(&mut self) -> &mut Option<Times>;
    fn previous_parent(&self) -> &Value<Uuid>;
    fn previous_parent_mut(&mut self) -> &mut Value<Uuid>;
    fn custom_icon_mut(&mut self) -> &mut Value<Uuid>;
    /// Takes the reference to a custom icon from another version, with the
    /// attributes that it has there.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    fn take_icon(&mut self, other: &Self) -> Result<()>;
    /// Forgets the attributes of values that are not there any more.
    fn tidy(&mut self);
    /// Marks as protected what is protected in another version with the same
    /// content.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    fn join_marks(&mut self, other: &Self) -> Result<()>;
    /// Takes from another form of the same version what a file can lack, see
    /// `fuller`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    fn fill(&mut self, other: &Self, digester: &mut Digester) -> Result<()>;
    /// A copy without anything that a file can lack.
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    fn bare(&self) -> Result<Self>;
    /// Whether another version certainly has the same of what a file can lack,
    /// and the same custom icon.
    fn has_same_parts(&self, other: &Self) -> bool;
}

impl Versioned for EntryVersion {
    fn copy(&self) -> Result<Self> {
        self.copy_to_keep()
    }

    fn checksum(&self, digester: &mut Digester) -> Result<Checksum> {
        digester.version(self)
    }

    fn checksum_without_icon(&self, digester: &mut Digester) -> Result<Checksum> {
        digester.version_without_icon(self)
    }

    fn times(&self) -> Option<&Times> {
        self.times.as_ref()
    }

    fn times_mut(&mut self) -> &mut Option<Times> {
        &mut self.times
    }

    fn previous_parent(&self) -> &Value<Uuid> {
        &self.previous_parent
    }

    fn previous_parent_mut(&mut self) -> &mut Value<Uuid> {
        &mut self.previous_parent
    }

    fn custom_icon_mut(&mut self) -> &mut Value<Uuid> {
        &mut self.custom_icon
    }

    fn take_icon(&mut self, other: &Self) -> Result<()> {
        self.custom_icon.clone_from(&other.custom_icon);
        let attributes = attributes(&other.unknown, CUSTOM_ICON)?;
        self.unknown
            .set_value_attributes(CUSTOM_ICON.into(), attributes)
    }

    fn tidy(&mut self) {
        forget_absent_values(self);
    }

    fn join_marks(&mut self, other: &Self) -> Result<()> {
        join_pairs(
            &mut self.fields,
            &other.fields,
            |field| field.name.expose(),
            |own, other| {
                own.protected |= other.protected;
                Ok(())
            },
        )?;
        join_pairs(
            &mut self.attachments,
            &other.attachments,
            |file| file.name.expose(),
            |own, other| {
                own.content.join_flags(&other.content);
                Ok(())
            },
        )
    }

    fn fill(&mut self, other: &Self, digester: &mut Digester) -> Result<()> {
        fill_version(self, other, digester)
    }

    fn bare(&self) -> Result<Self> {
        bare_version(self)
    }

    fn has_same_parts(&self, other: &Self) -> bool {
        has_same_parts(self, other)
    }
}

impl Versioned for Group {
    fn copy(&self) -> Result<Self> {
        self.copy_alone()
    }

    fn checksum(&self, digester: &mut Digester) -> Result<Checksum> {
        digester.group(self)
    }

    fn checksum_without_icon(&self, digester: &mut Digester) -> Result<Checksum> {
        digester.group_without_icon(self)
    }

    fn times(&self) -> Option<&Times> {
        self.times.as_ref()
    }

    fn times_mut(&mut self) -> &mut Option<Times> {
        &mut self.times
    }

    fn previous_parent(&self) -> &Value<Uuid> {
        &self.previous_parent
    }

    fn previous_parent_mut(&mut self) -> &mut Value<Uuid> {
        &mut self.previous_parent
    }

    fn custom_icon_mut(&mut self) -> &mut Value<Uuid> {
        &mut self.custom_icon
    }

    fn take_icon(&mut self, other: &Self) -> Result<()> {
        self.custom_icon.clone_from(&other.custom_icon);
        let attributes = attributes(&other.unknown, CUSTOM_ICON)?;
        self.unknown
            .set_value_attributes(CUSTOM_ICON.into(), attributes)
    }

    fn tidy(&mut self) {
        forget_absent_values_of_group(self);
    }

    fn join_marks(&mut self, _: &Self) -> Result<()> {
        Ok(())
    }

    fn fill(&mut self, other: &Self, digester: &mut Digester) -> Result<()> {
        fill_group(self, other, digester)
    }

    fn bare(&self) -> Result<Self> {
        bare_group(self)
    }

    fn has_same_parts(&self, other: &Self) -> bool {
        has_same_parts_of_group(self, other)
    }
}

/// When a version was changed.
pub(super) fn changed(version: &impl Versioned) -> Option<Time> {
    version.times()?.last_modified.get()
}

/// The key of a version.
pub(super) fn key(version: &impl Versioned, digester: &mut Digester) -> Result<Key> {
    Ok(Key {
        time: changed(version),
        checksum: version.checksum(digester)?,
    })
}

/// Calls `join` for the members of two lists that belong together: those with
/// the same name and, if there are several, the same place among them.
///
/// # Errors
///
/// Those of `join` and [`crate::Error::OutOfMemory`].
pub(super) fn join_pairs<T>(
    own: &mut [T],
    other: &[T],
    name: impl Fn(&T) -> &str,
    mut join: impl FnMut(&mut T, &T) -> Result<()>,
) -> Result<()> {
    let mut own = collect(own.iter_mut().enumerate())?;
    own.sort_unstable_by(|(place, left), (other_place, right)| {
        let names = name(left).cmp(name(right));
        names.then(place.cmp(other_place))
    });
    let mut other = sorted(other, &name)?.into_iter().peekable();
    for (_, own) in own {
        while other.next_if(|other| name(other) < name(own)).is_some() {}
        if let Some(other) = other.next_if(|other| name(other) == name(own)) {
            join(own, other)?;
        }
    }
    Ok(())
}

/// Where an object is and since when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Location {
    pub(super) time: Option<Time>,
    /// `None` only for the topmost group.
    pub(super) parent: Option<Uuid>,
    pub(super) previous: Value<Uuid>,
    pub(super) changed: Value<Time>,
}

impl Location {
    pub(super) fn of(version: &impl Versioned, parent: Option<Uuid>) -> Self {
        let times = version.times();
        let changed = times.map_or(Value::Absent, |times| times.location_changed.clone());
        Self {
            time: changed.get(),
            parent,
            previous: version.previous_parent().clone(),
            changed,
        }
    }

    /// The place that counts, or `None` if no side has the object.
    pub(super) fn newer_of(places: Both<Option<Self>>) -> Option<Self> {
        match (places.local, places.remote) {
            (Some(local), Some(remote)) => Some(Self::newer(&Both { local, remote })),
            (only, None) | (None, only) => only,
        }
    }

    /// The place that counts: the one of the newer move (SYNC-17), and of two
    /// moves in the same second the one of the remote side (SYNC-17a).
    ///
    /// If both mean the same place, one of the files can still lack the group in
    /// which the object was before, see `fuller`.
    pub(super) fn newer(places: &Both<Self>) -> Self {
        let side = places.as_ref().map(|place| place.time).later();
        let mut newer = places.get(side).clone();
        let other = places.get(side.other());
        if (newer.time, newer.parent) == (other.time, other.parent) {
            fill_previous(&mut newer.previous, &other.previous);
        }
        newer
    }
}

/// The greater of two values. One that is known counts more than one that is
/// not.
fn greater<T: Ord + Clone>(values: &Both<Value<T>>) -> Value<T> {
    let key = |value: &Value<T>| (value.known().is_some(), value.clone());
    let keys = values.as_ref().map(key);
    values.get(keys.greater()).clone()
}

/// The current version of an object that both sides have.
///
/// It is the version of the side `winner`, apart from what does not belong to
/// its content: the place, which follows the newer move, and the time and the
/// number of the uses, of which the greater ones count.
///
/// If both sides have the same version, they can still differ in how they
/// write it down, for example because one of them leaves out empty fields.
/// Then always the same form is taken, and what is protected on one side is
/// protected.
pub(super) fn current<T: Versioned>(
    versions: &Both<&T>,
    keys: &Both<Key>,
    winner: Side,
    location: &Location,
    digester: &mut Digester,
) -> Result<T> {
    let uses = versions.map(|version| {
        let times = version.times();
        times.map_or_else(Default::default, |times| {
            (times.last_accessed.clone(), times.usage_count.clone())
        })
    });
    let last_accessed = greater(&uses.as_ref().map(|(time, _)| time.clone()));
    let usage_count = greater(&uses.as_ref().map(|(_, count)| count.clone()));
    let settled = |version: &T| {
        let mut version = version.copy()?;
        let has_times = version.times().is_some();
        let has_values =
            !last_accessed.is_absent() || !usage_count.is_absent() || !location.changed.is_absent();
        if has_times || has_values {
            let times = version.times_mut().get_or_insert_default();
            times.last_accessed = last_accessed.clone();
            times.usage_count = usage_count.clone();
            times.location_changed = location.changed.clone();
        }
        *version.previous_parent_mut() = location.previous.clone();
        version.tidy();
        Ok(version)
    };
    let version = settled(versions.get(winner))?;
    if !keys.is_same() {
        return Ok(version);
    }
    let other = settled(versions.get(winner.other()))?;
    same_form(version, [other], digester)
}

/// One of several forms of the same version, on every device the same one: the
/// one that was moved and used last. What is protected in one of them is
/// protected, and what it lacks comes from the others.
pub(super) fn same_form<T: Versioned>(
    mut first: T,
    others: impl IntoIterator<Item = T>,
    digester: &mut Digester,
) -> Result<T> {
    // First all get the same marks. Otherwise the marks could decide about the
    // form, and with it the order in which devices meet.
    let mut others = collect(others)?;
    others
        .iter()
        .try_for_each(|other| first.join_marks(other))?;
    others
        .iter_mut()
        .try_for_each(|other| other.join_marks(&first))?;
    // An entry that was moved and then changed has its old version with the new
    // place in the history, and another device still has it with the old one.
    let age = |form: &T| {
        let times = form.times()?;
        let (moved, used) = (times.location_changed.get(), times.last_accessed.get());
        Some((moved, used, times.usage_count.get()))
    };
    let is_newer = |one: &T, other: &T| {
        let order = age(one).cmp(&age(other));
        order.then_with(|| one.cmp(other)).is_gt()
    };
    for other in &mut others {
        if is_newer(other, &first) {
            core::mem::swap(&mut first, other);
        }
    }
    for other in &others {
        first.fill(other, digester)?;
    }
    Ok(first)
}
