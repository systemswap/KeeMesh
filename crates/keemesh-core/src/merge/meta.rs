//! The settings of the database (SYNC-20).
//!
//! Settings that a program changes together have one common time and are taken
//! together. What has no time of its own follows the time of the settings as a
//! whole. If both sides are equally new, the settings of the remote side count.
//! The state of the view is the one of the local side: it belongs to the device
//! and never counts as a difference.

use std::collections::{HashMap, HashSet};

use super::{
    Conflict, Setting, Subject,
    checksum::Checksum,
    compare::has_unknown,
    encoding::Digester,
    fuller::{attributes, fill_item},
    limits::Limits,
    lists::{numbered, unite_lists},
    side::{Both, Side},
    unknown::unite,
    versions::Key,
};
use crate::{
    edit::HistoryLimits,
    error::Result,
    memory::{add, insert, push},
    model::{
        CustomData, CustomDataItem, MemoryProtection, Meta, NOTHING, Time, Unknown, Uuid, Value,
    },
    secret::SharedText,
};

/// Settings with a common time.
struct Block {
    setting: Setting,
    /// The names of the elements. The attributes of a value go where the value
    /// goes: they can say that it is encrypted.
    elements: &'static [&'static str],
    changed: fn(&Meta) -> &Value<Time>,
    /// The group that is chosen, if this is about a group.
    group: Option<ChosenGroup>,
    /// Puts the values into a checksum.
    write: fn(&Meta, &mut Digester) -> Result<()>,
    /// Copies the values and the time.
    copy: fn(&Meta, &mut Meta) -> Result<()>,
}

/// A group that the settings name.
struct ChosenGroup {
    element: &'static str,
    of: fn(&Meta) -> Option<Uuid>,
    copy: fn(&Meta, &mut Meta),
}

const BLOCKS: [Block; 6] = [
    Block {
        setting: Setting::Name,
        elements: &["DatabaseName", "DatabaseNameChanged"],
        changed: |meta| &meta.name_changed,
        group: None,
        write: |meta, out| out.text(meta.name.as_ref()),
        copy: |from, to| {
            to.name.clone_from(&from.name);
            to.name_changed.clone_from(&from.name_changed);
            Ok(())
        },
    },
    Block {
        setting: Setting::Description,
        elements: &["DatabaseDescription", "DatabaseDescriptionChanged"],
        changed: |meta| &meta.description_changed,
        group: None,
        write: |meta, out| out.text(meta.description.as_ref()),
        copy: |from, to| {
            to.description.clone_from(&from.description);
            to.description_changed.clone_from(&from.description_changed);
            Ok(())
        },
    },
    Block {
        setting: Setting::DefaultUserName,
        elements: &["DefaultUserName", "DefaultUserNameChanged"],
        changed: |meta| &meta.default_user_name_changed,
        group: None,
        write: |meta, out| out.text(meta.default_user_name.as_ref()),
        copy: |from, to| {
            to.default_user_name.clone_from(&from.default_user_name);
            let changed = &from.default_user_name_changed;
            to.default_user_name_changed.clone_from(changed);
            Ok(())
        },
    },
    Block {
        setting: Setting::RecycleBin,
        elements: &["RecycleBinEnabled", "RecycleBinUUID", "RecycleBinChanged"],
        changed: |meta| &meta.recycle_bin_changed,
        group: Some(ChosenGroup {
            element: "RecycleBinUUID",
            of: Meta::recycle_bin,
            copy: |from, to| to.recycle_bin.clone_from(&from.recycle_bin),
        }),
        write: |meta, out| {
            out.flag(meta.is_recycle_bin_enabled())?;
            out.uuid(meta.recycle_bin())
        },
        copy: |from, to| {
            to.recycle_bin_enabled.clone_from(&from.recycle_bin_enabled);
            to.recycle_bin.clone_from(&from.recycle_bin);
            to.recycle_bin_changed.clone_from(&from.recycle_bin_changed);
            Ok(())
        },
    },
    Block {
        setting: Setting::EntryTemplates,
        elements: &["EntryTemplatesGroup", "EntryTemplatesGroupChanged"],
        changed: |meta| &meta.entry_templates_group_changed,
        group: Some(ChosenGroup {
            element: "EntryTemplatesGroup",
            of: Meta::entry_templates_group,
            copy: |from, to| {
                let group = &from.entry_templates_group;
                to.entry_templates_group.clone_from(group);
            },
        }),
        write: |meta, out| out.uuid(meta.entry_templates_group()),
        copy: |from, to| {
            let group = &from.entry_templates_group;
            to.entry_templates_group.clone_from(group);
            let changed = &from.entry_templates_group_changed;
            to.entry_templates_group_changed.clone_from(changed);
            Ok(())
        },
    },
    GENERAL,
];

/// Everything without a time of its own. The limits for the histories have rules of
/// their own, see `limits`.
const GENERAL: Block = Block {
    setting: Setting::General,
    elements: &[
        "SettingsChanged",
        "MaintenanceHistoryDays",
        "Color",
        "MasterKeyChangeRec",
        "MasterKeyChangeForce",
    ],
    changed: |meta| &meta.settings_changed,
    group: None,
    write: write_general,
    copy: |from, to| {
        to.settings_changed.clone_from(&from.settings_changed);
        let days = &from.maintenance_history_days;
        to.maintenance_history_days.clone_from(days);
        to.colour.clone_from(&from.colour);
        let recommended = &from.master_key_change_recommended;
        to.master_key_change_recommended.clone_from(recommended);
        let forced = &from.master_key_change_forced;
        to.master_key_change_forced.clone_from(forced);
        to.memory_protection = from
            .memory_protection
            .as_ref()
            .map(MemoryProtection::copy)
            .transpose()?;
        Ok(())
    },
};

fn write_general(meta: &Meta, out: &mut Digester) -> Result<()> {
    out.number(meta.maintenance_history_days().into())?;
    out.colour(meta.colour.as_ref())?;
    out.optional(meta.master_key_change_recommended_after(), Digester::number)?;
    out.optional(meta.master_key_change_forced_after(), Digester::number)?;
    for name in crate::model::field_name::STANDARD {
        out.flag(meta.protects(name))?;
    }
    Ok(())
}

impl Block {
    fn key(&self, meta: &Meta, digester: &mut Digester) -> Result<Key> {
        digester.begin(b"KeeMesh 1 settings")?;
        (self.write)(meta, digester)?;
        Ok(Key {
            time: (self.changed)(meta).get(),
            checksum: digester.finish(),
        })
    }

    /// The chosen group, if the one of the newer side is not in the merged database and
    /// the other side names one that is. Without a valid recycle bin, the old one would
    /// turn into a normal group.
    ///
    /// Only the group comes from the other side then. If its time came along, three
    /// devices could go round in a circle: the newest settings name a group that is gone
    /// and give way to the oldest ones, which are older than those of the third device,
    /// which are older than the newest ones. Each device would write its own for ever.
    fn group_of_other_side(
        &self,
        meta: &Both<&Meta>,
        newer: Side,
        has_group: impl Fn(&Uuid) -> bool,
    ) -> Option<&ChosenGroup> {
        let group = self.group.as_ref()?;
        let is_there = meta.map(|meta| (group.of)(meta).map(|group| has_group(&group)));
        let is_gone = *is_there.get(newer) == Some(false);
        (is_gone && *is_there.get(newer.other()) == Some(true)).then_some(group)
    }

    /// Settings with nothing but this block and the attributes of its values.
    fn alone(&self, meta: &Meta) -> Result<Meta> {
        let mut alone = Meta::default();
        self.give(meta, &mut alone)?;
        Ok(alone)
    }

    fn give(&self, from: &Meta, to: &mut Meta) -> Result<()> {
        (self.copy)(from, to)?;
        give_attributes(self.elements, &from.unknown, &mut to.unknown)
    }
}

/// Gives certain values the attributes that they have elsewhere.
pub(super) fn give_attributes(elements: &[&str], from: &Unknown, to: &mut Unknown) -> Result<()> {
    if from.is_empty() && to.is_empty() {
        return Ok(());
    }
    for name in elements {
        to.set_value_attributes(SharedText::from(*name), attributes(from, name)?)?;
    }
    Ok(())
}

/// When each side has changed its settings, apart from those with a time of their
/// own.
pub(super) struct Settings {
    changed: Both<Option<Time>>,
}

fn times(keys: &Both<Key>) -> Both<Option<Time>> {
    keys.as_ref().map(|key| key.time)
}

impl Settings {
    pub(super) fn of(meta: &Both<&Meta>) -> Self {
        let changed = meta.map(|meta| meta.settings_changed.get());
        Self { changed }
    }

    /// The side with the newer settings. What has no time of its own comes from
    /// it.
    pub(super) fn newer(&self) -> Side {
        self.changed.later()
    }

    /// The merged settings without the custom icons. `has_group` says whether a
    /// group is in the merged database.
    pub(super) fn unite(
        &self,
        meta: &Both<&Meta>,
        limits: &Limits,
        has_group: impl Fn(&Uuid) -> bool,
        digester: &mut Digester,
        conflicts: &mut Vec<Conflict>,
    ) -> Result<Meta> {
        let unknown = meta.map(|meta| &meta.unknown);
        let mut united = Meta {
            generator: meta
                .map(|meta| meta.generator.clone())
                .into_iter()
                .max()
                .flatten(),
            last_selected_group: meta.local.last_selected_group.clone(),
            last_top_visible_group: meta.local.last_top_visible_group.clone(),
            unknown: unite(&unknown, self.newer(), digester)?,
            ..Meta::default()
        };
        for block in &BLOCKS {
            let keys = meta.try_map(|meta| block.key(meta, digester))?;
            let newer = times(&keys).later();
            if keys.is_same() {
                // The attributes stay those of both sides together: one of them
                // can lack some.
                let alone = meta.try_map(|meta| block.alone(meta))?;
                (block.copy)(alone.get(alone.greater()), &mut united)?;
                continue;
            }
            block.give(meta.get(newer), &mut united)?;
            let mut discarded = newer.other();
            if let Some(group) = block.group_of_other_side(meta, newer, &has_group) {
                let from = meta.get(newer.other());
                (group.copy)(from, &mut united);
                give_attributes(&[group.element], &from.unknown, &mut united.unknown)?;
                discarded = newer;
            }
            if keys.local.time == keys.remote.time {
                let conflict = Conflict {
                    subject: Subject::Setting(block.setting),
                    discarded,
                };
                push(conflicts, conflict)?;
            }
        }
        limits.give(meta, &mut united, conflicts)?;
        let protection = meta.map(unknown_protection);
        let protection = unite(&protection, self.newer(), digester)?;
        if !protection.is_empty() || united.memory_protection.is_some() {
            let settings = united.memory_protection.get_or_insert_default();
            settings.unknown = protection;
        }
        self.unite_master_key(meta, &mut united)?;
        united.custom_data = unite_data(meta, self.newer(), digester, conflicts)?;
        Ok(united)
    }

    /// When the master key was changed, and whether the user has to change it
    /// once more.
    ///
    /// The demand is part of the general settings, but it also ends when the
    /// key is changed, and that does not count as a change of the settings.
    fn unite_master_key(&self, meta: &Both<&Meta>, united: &mut Meta) -> Result<()> {
        const CHANGED: &str = "MasterKeyChanged";
        const FORCED_ONCE: &str = "MasterKeyChangeForceOnce";
        let changed = meta.map(|meta| meta.master_key_changed.get());
        let changes = meta.map(|meta| (meta.master_key_changed.get(), &meta.master_key_changed));
        let newest = meta.get(changes.greater());
        united
            .master_key_changed
            .clone_from(&newest.master_key_changed);
        give_attributes(&[CHANGED], &newest.unknown, &mut united.unknown)?;

        let settings = self.changed.into_iter().max();
        let is_changed_later = !changed.is_same() && changed.into_iter().max() > settings;
        let side = if is_changed_later {
            changed.greater()
        } else {
            self.newer()
        };
        let source = meta.get(side);
        let forced = &source.master_key_change_forced_once;
        united.master_key_change_forced_once.clone_from(forced);
        give_attributes(&[FORCED_ONCE], &source.unknown, &mut united.unknown)
    }
}

/// What is unknown among the marks for the standard fields.
fn unknown_protection(meta: &Meta) -> &Unknown {
    let settings = meta.memory_protection.as_ref();
    settings.map_or(&NOTHING, |settings| &settings.unknown)
}

/// How an item of the custom data is found on the other side: by its name, or
/// by its content if it has none.
type ItemKey<'m> = ((Option<&'m str>, Option<Checksum>), usize);

/// The items that count, by what they are found: of several with the same name
/// the last one.
fn items<'m>(
    meta: &'m Meta,
    digester: &mut Digester,
) -> Result<Vec<(ItemKey<'m>, CustomDataItem)>> {
    let items = meta.custom_data.iter().flat_map(|data| &data.items);
    let mut names = HashSet::new();
    let mut keyed = Vec::new();
    for item in items.rev() {
        let name = item.key.as_ref().map(SharedText::expose);
        let key = match name {
            Some(name) if !add(&mut names, name)? => continue,
            Some(name) => (Some(name), None),
            None => (None, Some(digester.item(item)?)),
        };
        push(&mut keyed, (key, item.copy()?))?;
    }
    keyed.reverse();
    numbered(keyed)
}

fn item_key(item: &CustomDataItem, digester: &mut Digester) -> Result<Key> {
    Ok(Key {
        time: item.last_modified.get(),
        checksum: digester.item(item)?,
    })
}

/// The item of both sides, each one with what its file lacks, if they are the
/// same apart from that.
fn items_with_fuller_forms(
    both: Both<CustomDataItem>,
    digester: &mut Digester,
) -> Result<Both<CustomDataItem>> {
    if both.is_same() {
        return Ok(both);
    }
    let mut filled = both.as_ref().try_map(CustomDataItem::copy)?;
    fill_item(&mut filled.local, &both.remote, digester)?;
    fill_item(&mut filled.remote, &both.local, digester)?;
    let keys = filled.as_ref().try_map(|item| item_key(item, digester))?;
    Ok(if keys.is_same() { filled } else { both })
}

/// Unites the custom data of the database, item by item. Nothing says that an
/// item was deleted, so one that only one side has is taken.
fn unite_data(
    meta: &Both<&Meta>,
    newer: Side,
    digester: &mut Digester,
    conflicts: &mut Vec<Conflict>,
) -> Result<Option<CustomData>> {
    let data = meta.map(|meta| meta.custom_data.as_ref());
    if data.is_same() {
        return data.local.map(CustomData::copy).transpose();
    }
    let unknown = data.map(|data| data.map_or(&NOTHING, |data| &data.unknown));
    let unknown = unite(&unknown, newer, digester)?;
    let items = meta.try_map(|meta| items(meta, digester))?;
    let items = unite_lists(items, |_, both| {
        let both = items_with_fuller_forms(both, digester)?;
        let keys = both.as_ref().try_map(|item| item_key(item, digester))?;
        if keys.is_same() {
            return Ok(both.local.max(both.remote));
        }
        // Without a time, an item does not say which one is newer. The newer
        // settings are the best hint then.
        let times = times(&keys);
        let has_time = times.local.is_some() || times.remote.is_some();
        let side = if has_time { times.later() } else { newer };
        if keys.local.time == keys.remote.time {
            let conflict = Conflict {
                subject: Subject::CustomData(both.local.key.clone().unwrap_or_default()),
                discarded: side.other(),
            };
            push(conflicts, conflict)?;
        }
        Ok(both.into_side(side))
    })?;
    Ok(Some(CustomData { items, unknown }))
}

/// Whether a side has the settings of the merged database, apart from the state
/// of the view and the custom icons.
///
/// The target may lack what `fuller` lists. It may also have other limits for the
/// histories and not know that the master key was changed: there are programs that
/// keep their own values of these although everything else is new to them.
pub(super) fn has_all_settings(
    merged: &Meta,
    known: &Meta,
    is_target: bool,
    digester: &mut Digester,
) -> Result<bool> {
    let meta = Both {
        local: merged,
        remote: known,
    };
    for block in &BLOCKS {
        if !meta.try_map(|meta| block.key(meta, digester))?.is_same() {
            return Ok(false);
        }
    }
    let own_values = meta.map(|meta| {
        let is_forced = meta.is_master_key_change_forced_once();
        let limits = HistoryLimits::of(meta);
        (meta.master_key_changed.get(), is_forced, limits)
    });
    if !is_target && !own_values.is_same() || !has_all_data(&meta, is_target, digester)? {
        return Ok(false);
    }
    let data = meta.map(|meta| {
        let data = meta.custom_data.as_ref();
        data.map_or(&NOTHING, |data| &data.unknown)
    });
    let mut has =
        |unknown: Both<&Unknown>| has_unknown(unknown.local, unknown.remote, is_target, digester);
    Ok(has(meta.map(|meta| &meta.unknown))? && has(meta.map(unknown_protection))? && has(data)?)
}

fn has_all_data(meta: &Both<&Meta>, is_target: bool, digester: &mut Digester) -> Result<bool> {
    let items = meta.try_map(|meta| items(meta, digester))?;
    if items.local.len() != items.remote.len() {
        return Ok(false);
    }
    let mut known = HashMap::new();
    for (key, item) in items.remote {
        insert(&mut known, key, item)?;
    }
    for (key, item) in items.local {
        let Some(mut known) = known.remove(&key) else {
            return Ok(false);
        };
        if is_target {
            fill_item(&mut known, &item, digester)?;
        }
        if item_key(&item, digester)? != item_key(&known, digester)? {
            return Ok(false);
        }
    }
    Ok(true)
}
