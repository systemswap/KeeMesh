//! The settings of the database (SYNC-20).
//!
//! Settings that a program changes together have one common time and are taken
//! together. What has no time of its own follows the time of the settings as a
//! whole. The state of the view is the one of the local side: it belongs to the
//! device and never counts as a difference.

use std::collections::HashSet;

use super::{
    Conflict, Setting, Subject,
    checksum::Checksum,
    encoding::Digester,
    lists::{numbered, unite_lists},
    side::{Both, Side},
    unknown::{Priority, unite},
    versions::Key,
};
use crate::{
    error::Result,
    memory::{add, collect, push, try_collect},
    model::{
        Attributes, CustomData, CustomDataItem, MemoryProtection, Meta, NOTHING, Time, Unknown,
        Uuid, Value,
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
    group: fn(&Meta) -> Option<Uuid>,
    /// Puts the values into a checksum.
    write: fn(&Meta, &mut Digester) -> Result<()>,
    /// Copies the values and the time.
    copy: fn(&Meta, &mut Meta) -> Result<()>,
}

const BLOCKS: [Block; 6] = [
    Block {
        setting: Setting::Name,
        elements: &["DatabaseName", "DatabaseNameChanged"],
        changed: |meta| &meta.name_changed,
        group: |_| None,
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
        group: |_| None,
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
        group: |_| None,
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
        group: Meta::recycle_bin,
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
        group: Meta::entry_templates_group,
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

/// Everything without a time of its own.
const GENERAL: Block = Block {
    setting: Setting::General,
    elements: &[
        "SettingsChanged",
        "MaintenanceHistoryDays",
        "Color",
        "MasterKeyChangeRec",
        "MasterKeyChangeForce",
        "HistoryMaxItems",
        "HistoryMaxSize",
    ],
    changed: |meta| &meta.settings_changed,
    group: |_| None,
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
        to.history_max_items.clone_from(&from.history_max_items);
        to.history_max_size.clone_from(&from.history_max_size);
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
    let default = MemoryProtection::default();
    let protection = meta.memory_protection.as_ref().unwrap_or(&default);
    out.unknown(&protection.unknown)?;
    out.optional(meta.history_max_items(), Digester::number)?;
    out.optional(meta.history_max_size(), Digester::number)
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

    /// Whose values count. A group that is not in the merged database gives way to
    /// one that is: without a valid recycle bin, the old one would turn into a
    /// normal group.
    fn side(
        &self,
        meta: &Both<&Meta>,
        keys: &Both<Key>,
        has_group: impl Fn(&Uuid) -> bool,
    ) -> Side {
        let newer = keys.greater();
        let is_there = meta.map(|meta| (self.group)(meta).map(|group| has_group(&group)));
        match (is_there.get(newer), is_there.get(newer.other())) {
            (Some(false), Some(true)) => newer.other(),
            _ => newer,
        }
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
fn give_attributes(elements: &[&str], from: &Unknown, to: &mut Unknown) -> Result<()> {
    if from.is_empty() && to.is_empty() {
        return Ok(());
    }
    for name in elements {
        let attributes = Attributes::new(collect(from.value_attributes(name).iter().cloned())?)?;
        to.set_value_attributes(SharedText::from(*name), attributes)?;
    }
    Ok(())
}

/// What the settings of both sides say about each other.
pub(super) struct Settings {
    general: Both<Key>,
}

impl Settings {
    pub(super) fn compare(meta: &Both<&Meta>, digester: &mut Digester) -> Result<Self> {
        let general = meta.try_map(|meta| GENERAL.key(meta, digester))?;
        Ok(Self { general })
    }

    /// Whose unknown content counts.
    pub(super) fn priority(&self) -> Priority {
        let times = self.general.as_ref().map(|key| key.time);
        if times.is_same() {
            Priority::Checksum
        } else {
            Priority::Side(times.greater())
        }
    }

    /// The side from which the limits for the history come.
    pub(super) fn general(&self) -> Side {
        self.general.greater()
    }

    /// The merged settings without the custom icons. `has_group` says whether a
    /// group is in the merged database.
    pub(super) fn unite(
        &self,
        meta: &Both<&Meta>,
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
            unknown: unite(&unknown, self.priority(), digester)?,
            ..Meta::default()
        };
        for block in &BLOCKS {
            let keys = meta.try_map(|meta| block.key(meta, digester))?;
            let side = block.side(meta, &keys, &has_group);
            if keys.is_same() {
                let alone = meta.try_map(|meta| block.alone(meta))?;
                block.give(alone.get(alone.greater()), &mut united)?;
                continue;
            }
            block.give(meta.get(side), &mut united)?;
            if keys.local.time == keys.remote.time {
                let conflict = Conflict {
                    subject: Subject::Setting(block.setting),
                    discarded: side.other(),
                };
                push(conflicts, conflict)?;
            }
        }
        self.unite_master_key(meta, &mut united)?;
        united.custom_data = unite_data(meta, self.priority(), digester, conflicts)?;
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

        let settings = self.general.as_ref().map(|key| key.time).into_iter().max();
        let is_changed_later = !changed.is_same() && changed.into_iter().max() > settings;
        let side = if is_changed_later {
            changed.greater()
        } else if self.general.is_same() {
            let forced = meta.map(|meta| &meta.master_key_change_forced_once);
            forced.greater()
        } else {
            self.general.greater()
        };
        let source = meta.get(side);
        let forced = &source.master_key_change_forced_once;
        united.master_key_change_forced_once.clone_from(forced);
        give_attributes(&[FORCED_ONCE], &source.unknown, &mut united.unknown)
    }
}

/// How an item of the custom data is found on the other side: by its name, or
/// by its content if it has none.
type ItemKey<'m> = ((Option<&'m str>, Option<Checksum>), usize);

/// The items that count, by what they are found: of several with the same name
/// the last one.
fn items<'m>(
    meta: &'m Meta,
    digester: &mut Digester,
) -> Result<Vec<(ItemKey<'m>, &'m CustomDataItem)>> {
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
        push(&mut keyed, (key, item))?;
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

/// Unites the custom data of the database, item by item. Nothing says that an
/// item was deleted, so one that only one side has is taken.
fn unite_data(
    meta: &Both<&Meta>,
    priority: Priority,
    digester: &mut Digester,
    conflicts: &mut Vec<Conflict>,
) -> Result<Option<CustomData>> {
    let data = meta.map(|meta| meta.custom_data.as_ref());
    if data.is_same() {
        return data.local.map(CustomData::copy).transpose();
    }
    let unknown = data.map(|data| data.map_or(&NOTHING, |data| &data.unknown));
    let unknown = unite(&unknown, priority, digester)?;
    let items = meta.try_map(|meta| items(meta, digester))?;
    let items = unite_lists(items, |_, both| {
        let keys = both.try_map(|item| item_key(item, digester))?;
        if keys.is_same() {
            return Ok(both.local.max(both.remote));
        }
        // Without a time, an item does not say which one is newer. The newer
        // settings are the best hint then.
        let side = match priority {
            Priority::Side(side) if keys.local.time.max(keys.remote.time).is_none() => side,
            _ => keys.greater(),
        };
        if keys.local.time == keys.remote.time {
            let conflict = Conflict {
                subject: Subject::CustomData(both.local.key.clone().unwrap_or_default()),
                discarded: side.other(),
            };
            push(conflicts, conflict)?;
        }
        Ok(*both.get(side))
    })?;
    let items = try_collect(items.into_iter().map(CustomDataItem::copy))?;
    Ok(Some(CustomData { items, unknown }))
}

/// Whether two databases have the same settings, apart from the state of the
/// view and the custom icons.
pub(super) fn are_same_settings(meta: &Both<&Meta>, digester: &mut Digester) -> Result<bool> {
    for block in &BLOCKS {
        if !meta.try_map(|meta| block.key(meta, digester))?.is_same() {
            return Ok(false);
        }
    }
    let master_key = meta.map(|meta| {
        let is_forced = meta.is_master_key_change_forced_once();
        (meta.master_key_changed.get(), is_forced)
    });
    let items = meta.try_map(|meta| {
        let mut keys = Vec::new();
        for (key, item) in items(meta, digester)? {
            push(&mut keys, (key, item_key(item, digester)?))?;
        }
        keys.sort_unstable();
        Ok(keys)
    })?;
    let unknown_data = meta.map(|meta| {
        let data = meta.custom_data.as_ref();
        data.map_or(&NOTHING, |data| &data.unknown)
    });
    let unknown = meta.map(|meta| &meta.unknown);
    Ok(master_key.is_same() && items.is_same() && unknown_data.is_same() && unknown.is_same())
}
