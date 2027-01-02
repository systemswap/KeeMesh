//! Whether the result has what the files hold beside the groups and entries.

use std::collections::{HashMap, HashSet};

use super::{
    Proof,
    objects::{is_newest, not_older},
    unknown::is_united,
};
use crate::{
    error::Result,
    memory::{add, insert},
    merge::side::Both,
    model::{CustomDataItem, Database, Meta, NOTHING, Unknown},
    secret::SharedText,
};

/// The custom data of a side, as other programs find it.
struct Items<'m> {
    /// Of several with the same name the last one.
    named: HashMap<&'m str, &'m CustomDataItem>,
    /// The values of those without a name.
    others: HashSet<&'m str>,
}

impl<'m> Items<'m> {
    fn of(meta: &'m Meta) -> Result<Self> {
        let mut items = Self {
            named: HashMap::new(),
            others: HashSet::new(),
        };
        for item in meta.custom_data.iter().flat_map(|data| &data.items) {
            if let Some(key) = &item.key {
                insert(&mut items.named, key.expose(), item)?;
            } else {
                add(&mut items.others, value(item))?;
            }
        }
        Ok(items)
    }
}

fn value(item: &CustomDataItem) -> &str {
    item.value.as_ref().map_or("", SharedText::expose)
}

impl Proof<'_, '_> {
    /// Whether the time of the last change of the master key is not older than on a side.
    pub(super) fn knows_change_of_master_key(&self) -> bool {
        let sides = self.sides.as_ref();
        let times = sides.map(|side| side.database.meta.master_key_changed.get());
        is_newest(self.merged.database.meta.master_key_changed.get(), times)
    }

    /// Whether every item of the custom data is there. Nothing in a file says that one was
    /// deleted. The value is the one of a side, and not the one of a side that has certainly
    /// changed it earlier.
    pub(super) fn has_custom_data(&self) -> Result<bool> {
        let data = self.sides.as_ref();
        let data = data.map(|side| side.database.meta.custom_data.as_ref());
        let merged = &self.merged.database.meta;
        // Mostly there is the same in all of them, or nothing.
        if data
            .into_iter()
            .all(|data| data == merged.custom_data.as_ref())
        {
            return Ok(true);
        }
        let sides = self.sides.as_ref();
        let sides = sides.try_map(|side| Items::of(&side.database.meta))?;
        let merged = Items::of(merged)?;
        let names = sides
            .as_ref()
            .into_iter()
            .flat_map(|side| side.named.keys());
        let mut all = names.chain(merged.named.keys());
        let mut others = sides.as_ref().into_iter().flat_map(|side| &side.others);
        Ok(all.all(|name| {
            let items = sides.as_ref().map(|side| side.named.get(name).copied());
            merged
                .named
                .get(name)
                .is_some_and(|own| is_item_of_a_side(own, items))
        }) && others.all(|own| merged.others.contains(own)))
    }

    /// Whether everything is there that this program does not know, outside of the groups
    /// and entries.
    pub(super) fn has_unknown_of_both(&self) -> Result<bool> {
        let places: [fn(&Database) -> &Unknown; 7] = [
            |database| &database.unknown,
            |database| &database.root_unknown,
            |database| &database.meta.unknown,
            |database| {
                let protection = database.meta.memory_protection.as_ref();
                protection.map_or(&NOTHING, |own| &own.unknown)
            },
            |database| {
                let data = database.meta.custom_data.as_ref();
                data.map_or(&NOTHING, |own| &own.unknown)
            },
            |database| {
                let icons = database.meta.custom_icons.as_ref();
                icons.map_or(&NOTHING, |own| &own.unknown)
            },
            |database| {
                let deleted = database.deleted_objects.as_ref();
                deleted.map_or(&NOTHING, |own| &own.unknown)
            },
        ];
        for unknown in places {
            let sides = self.sides.as_ref().map(|side| unknown(side.database));
            if !is_united(unknown(self.merged.database), &sides)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

fn is_item_of_a_side(merged: &CustomDataItem, items: Both<Option<&CustomDataItem>>) -> bool {
    let time = |item: &CustomDataItem| item.last_modified.get();
    let can_count = not_older(items, time);
    let mut can_count = can_count.into_iter().flatten();
    can_count.any(|own| value(own) == value(merged))
        && is_newest(time(merged), items.map(|item| item.and_then(time)))
}
