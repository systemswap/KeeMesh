//! The custom icons of a database.

use std::{collections::HashMap, sync::Arc};

use super::{
    clock::after,
    place::{is_known, problem},
    records::Records,
};
use crate::{
    error::{EditProblem, Result},
    memory::{collect, out_of_memory, push},
    model::{CustomIcon, Database, Entry, EntryVersion, Meta, Time, Times, Uuid, Value},
    secret::{SecretBytes, SharedText},
    xml::{can_hold, forget_absent_values, forget_absent_values_of_group},
};

/// Most characters in the name of a custom icon (ICON-12).
pub const MAX_ICON_NAME: usize = 64;

/// Where a custom icon is used.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IconUses {
    /// Number of groups with the icon.
    pub groups: usize,
    /// Number of entries that have the icon now.
    pub entries: usize,
    /// Number of earlier versions of entries that had the icon.
    pub earlier_versions: usize,
}

impl IconUses {
    /// Whether the icon is used nowhere, not even in an earlier version.
    #[must_use]
    pub fn is_unused(&self) -> bool {
        *self == Self::default()
    }
}

/// Counts for every custom icon of the database where it is used (ICON-20).
///
/// Icons without an identifier are not in the list: nothing can refer to them.
///
/// # Errors
///
/// [`crate::Error::OutOfMemory`].
pub fn icon_uses(database: &Database) -> Result<HashMap<Uuid, IconUses>> {
    let icons = database.meta.custom_icons.iter().flat_map(|all| &all.icons);
    let mut uses: HashMap<Uuid, IconUses> = HashMap::new();
    for uuid in icons.filter_map(|icon| icon.uuid) {
        uses.try_reserve(1).map_err(out_of_memory)?;
        uses.insert(uuid, IconUses::default());
    }
    let mut count = |icon: Option<Uuid>, number: fn(&mut IconUses) -> &mut usize| {
        if let Some(uses) = icon.and_then(|icon| uses.get_mut(&icon)) {
            let number = number(uses);
            *number = number.saturating_add(1);
        }
    };
    for group in database.groups() {
        count(group.custom_icon(), |uses| &mut uses.groups);
        for entry in &group.entries {
            count(entry.current.custom_icon(), |uses| &mut uses.entries);
            for version in entry.earlier_versions() {
                count(version.custom_icon(), |uses| &mut uses.earlier_versions);
            }
        }
    }
    Ok(uses)
}

/// When the newest version was changed that uses an icon, for every icon in
/// use. Groups, entries and the earlier versions of entries count.
///
/// # Errors
///
/// [`crate::Error::OutOfMemory`].
pub(crate) fn newest_icon_uses(database: &Database) -> Result<HashMap<Uuid, Time>> {
    let mut uses: HashMap<Uuid, Time> = HashMap::new();
    let mut note = |icon: Option<Uuid>, times: Option<&Times>| {
        let changed = times.and_then(|times| times.last_modified.get());
        if let (Some(icon), Some(time)) = (icon, changed) {
            uses.try_reserve(1).map_err(out_of_memory)?;
            let newest = uses.entry(icon).or_insert(time);
            *newest = time.max(*newest);
        }
        Ok(())
    };
    for group in database.groups() {
        note(group.custom_icon(), group.times.as_ref())?;
        for version in group.entries.iter().flat_map(Entry::versions) {
            note(version.custom_icon(), version.times.as_ref())?;
        }
    }
    Ok(uses)
}

/// Adds a custom icon and returns its identifier.
///
/// `image` is taken as it is. The caller has checked it and brought it into
/// the form in which it is stored (ICON-11), and knows whether the database
/// has the same image already (ICON-13).
///
/// # Errors
///
/// * [`EditProblem::IconName`] if the name has more than [`MAX_ICON_NAME`]
///   characters or a control character (ICON-12),
/// * [`crate::Error::NoRandomNumbers`] and [`crate::Error::OutOfMemory`].
pub fn add_icon(
    database: &mut Database,
    image: SecretBytes,
    name: &str,
    now: Time,
) -> Result<Uuid> {
    let name = checked_name(name)?;
    let mut uuid = Uuid::new_random()?;
    while is_known(database, uuid) {
        uuid = Uuid::new_random()?;
    }
    let icons = database.meta.custom_icons.get_or_insert_default();
    let icon = CustomIcon {
        uuid: Some(uuid),
        data: Arc::new(image).into(),
        name: Some(name),
        last_modified: now.into(),
        ..CustomIcon::default()
    };
    push(&mut icons.icons, icon)?;
    Ok(uuid)
}

fn checked_name(name: &str) -> Result<SharedText> {
    let is_short = name.chars().nth(MAX_ICON_NAME).is_none();
    if is_short && can_hold(name) && !name.chars().any(char::is_control) {
        SharedText::copy_of(name)
    } else {
        Err(problem(EditProblem::IconName))
    }
}

/// Gives a custom icon another name. Returns whether it had another one.
///
/// The icon was changed `now`, or a second after its last change if the clock
/// is behind that.
///
/// # Errors
///
/// * [`EditProblem::UnknownObject`] if there is no icon with this identifier,
/// * [`EditProblem::IconName`] as for [`add_icon`],
/// * [`crate::Error::OutOfMemory`].
pub fn rename_icon(database: &mut Database, icon: Uuid, name: &str, now: Time) -> Result<bool> {
    let icon = icon_mut(database, icon)?;
    if icon.name.as_ref().map_or("", SharedText::expose) == name {
        return Ok(false);
    }
    icon.name = Some(checked_name(name)?);
    icon.last_modified = after(now, &icon.last_modified).into();
    Ok(true)
}

/// Gives a custom icon another image, so that it changes wherever it is used
/// (ICON-21). Returns whether it had another one.
///
/// The image is taken as it is, see [`add_icon`]; the time is set as by
/// [`rename_icon`].
///
/// # Errors
///
/// [`EditProblem::UnknownObject`] if there is no icon with this identifier.
pub fn replace_icon_image(
    database: &mut Database,
    icon: Uuid,
    image: SecretBytes,
    now: Time,
) -> Result<bool> {
    let icon = icon_mut(database, icon)?;
    if icon.data.known().is_some_and(|data| **data == image) {
        return Ok(false);
    }
    icon.data = Arc::new(image).into();
    icon.last_modified = after(now, &icon.last_modified).into();
    Ok(true)
}

/// The icon that [`Meta::custom_icon`] gives, to be changed.
fn icon_mut(database: &mut Database, uuid: Uuid) -> Result<&mut CustomIcon> {
    let icons = database.meta.custom_icons.iter_mut();
    let icons = icons.flat_map(|all| &mut all.icons);
    let icon = icons.rev().find(|icon| icon.uuid == Some(uuid));
    icon.ok_or(problem(EditProblem::UnknownObject))
}

/// Deletes custom icons.
///
/// Whatever uses one of them gets the icon `replacement` or, without one,
/// shows its built-in icon again (ICON-22). That holds for groups, entries and
/// the earlier versions of entries, so nothing in the database refers to an
/// icon that is gone. [`icon_uses`] says beforehand how many are affected.
///
/// Each icon leaves a record in the list of deleted objects, so that the next
/// merge does not bring it back (ICON-24). Its time is `now`, or a second
/// after the last change of the icon and of everything that uses it if the
/// clock is behind that. A merge keeps an icon that an entry got after the
/// deletion (SYNC-19a); this device knew all these uses.
///
/// Groups and entries do not count as changed: they keep their times, and
/// entries get no earlier version. With a new time an entry would win the next
/// merge against a new password that another device has entered before, only
/// because of an icon.
///
/// # Errors
///
/// * [`EditProblem::UnknownObject`] if one of the icons does not exist, or if
///   the replacement does not exist or is one of them,
/// * [`EditProblem::RepeatedIdentifier`] if a group or an entry has the
///   identifier of one of the icons. A merge would delete it too.
/// * [`crate::Error::OutOfMemory`].
pub fn delete_icons(
    database: &mut Database,
    icons: &[Uuid],
    replacement: Option<Uuid>,
    now: Time,
) -> Result<()> {
    let mut unwanted = collect(icons.iter().copied())?;
    unwanted.sort_unstable();
    unwanted.dedup();
    let is_unwanted = |uuid: Uuid| unwanted.binary_search(&uuid).is_ok();
    let all = database.meta.custom_icons.iter().flat_map(|all| &all.icons);
    let mut existing = collect(all.filter_map(|icon| icon.uuid))?;
    existing.sort_unstable();
    let exists = |uuid: Uuid| existing.binary_search(&uuid).is_ok();
    let is_possible = unwanted.iter().all(|uuid| exists(*uuid))
        && replacement.is_none_or(|uuid| exists(uuid) && !is_unwanted(uuid));
    if !is_possible {
        return Err(problem(EditProblem::UnknownObject));
    }

    let mut records = Records::new();
    let uses = newest_icon_uses(database)?;
    let all = database.meta.custom_icons.iter().flat_map(|all| &all.icons);
    for icon in all {
        if let Some(uuid) = icon.uuid.filter(|uuid| is_unwanted(*uuid)) {
            let used = uses.get(&uuid).copied().map_or(Value::Absent, Value::Known);
            let time = after(now, &icon.last_modified).max(after(now, &used));
            records.add(uuid, time)?;
        }
    }
    records.write(database)?;
    if let Some(all) = &mut database.meta.custom_icons {
        all.icons.retain(|icon| !icon.uuid.is_some_and(is_unwanted));
    }
    database.change_icon_references(|reference: &mut Value<Uuid>| {
        let is_affected = reference.get().is_some_and(is_unwanted);
        if is_affected {
            *reference = replacement.map_or(Value::Absent, Value::Known);
        }
        is_affected
    });
    Ok(())
}

/// Deletes all custom icons that nothing uses, not even an earlier version of
/// an entry (ICON-23). Returns how many there were.
///
/// They leave records as in [`delete_icons`]. Icons without an identifier
/// stay, because no record could keep them away.
///
/// # Errors
///
/// [`EditProblem::RepeatedIdentifier`] and [`crate::Error::OutOfMemory`] as
/// for [`delete_icons`].
pub fn remove_unused_icons(database: &mut Database, now: Time) -> Result<usize> {
    let uses = icon_uses(database)?;
    let unused = uses.iter().filter(|(_, uses)| uses.is_unused());
    let unused = collect(unused.map(|(uuid, _)| *uuid))?;
    delete_icons(database, &unused, None, now)?;
    Ok(unused.len())
}

/// Leaves out a new reference to an icon that the database does not have. The
/// standard icon is shown then, and no file refers to a missing icon because
/// of this program (ICON-22). `before` is the icon that the object has; that
/// one stays, even if it is missing.
pub(super) fn drop_missing_icon(meta: &Meta, icon: &mut Value<Uuid>, before: Option<Uuid>) {
    let wanted = icon.get().filter(|uuid| !uuid.is_zero());
    if wanted.is_some_and(|uuid| before != Some(uuid) && meta.custom_icon(uuid).is_none()) {
        *icon = Value::Absent;
    }
}

impl Database {
    /// Calls `change` for every reference to a custom icon. It says whether it
    /// has changed the reference.
    pub(crate) fn change_icon_references(&mut self, change: impl Fn(&mut Value<Uuid>) -> bool) {
        self.change_versions(|version: &mut EntryVersion| {
            if change(&mut version.custom_icon) {
                forget_absent_values(version);
            }
        });
        self.change_groups(|group| {
            if change(&mut group.custom_icon) {
                forget_absent_values_of_group(group);
            }
        });
    }
}
