//! The icons, the settings and the custom data.

use std::collections::BTreeMap;

use keemesh_core::model::{Uuid, Value};

use super::{
    Rule, Rules,
    flat::{Flat, Placed},
    set,
};

/// The icons.
impl Rules {
    pub(super) fn icons(&mut self) {
        for uuid in self.expected.icons.keys().copied().collect::<Vec<_>>() {
            let sides = [&self.target, &self.source].map(|side| side.icons.get(&uuid));
            match sides {
                [Some(target), Some(source)] => {
                    let is_same_second = target.last_modified == source.last_modified;
                    let is_source_newer = source.last_modified.get() > target.last_modified.get();
                    let icon = if is_source_newer { source } else { target }.clone();
                    if self.expected.icons[&uuid] != icon {
                        self.expected.icons.insert(uuid, icon);
                        self.note(match is_same_second {
                            true => Rule::IconInSameSecond,
                            false => Rule::FormOfIcon,
                        });
                    }
                }
                [Some(icon), None] | [None, Some(icon)] => {
                    let Some((record, deleted)) = self.record(uuid) else {
                        continue;
                    };
                    let time = icon.last_modified.get();
                    if time <= Some(deleted) {
                        self.expected.icons.remove(&uuid);
                        self.expected.records.insert(uuid, record);
                        let is_in_doubt = time.is_none_or(|time| time == deleted);
                        self.note(match is_in_doubt {
                            true => Rule::IconInDoubt,
                            false => Rule::IconInUse,
                        });
                    }
                }
                [None, None] => panic!("an icon of neither side"),
            }
        }
        // The original leaves no reference to an icon that is not there.
        let icons = &self.expected.icons;
        let is_gone = |icon: &Value<Uuid>| icon.get().is_some_and(|own| !icons.contains_key(&own));
        for Placed { object, .. } in self.expected.groups.values_mut() {
            if is_gone(&object.custom_icon) {
                object.custom_icon = Value::Absent;
            }
        }
        for Placed { object, .. } in self.expected.entries.values_mut() {
            let earlier = object.history.iter_mut().flat_map(|own| &mut own.versions);
            for version in earlier.chain([&mut object.current]) {
                if is_gone(&version.custom_icon) {
                    version.custom_icon = Value::Absent;
                }
            }
        }
    }
}

/// The settings.
impl Rules {
    pub(super) fn settings(&mut self) {
        let target = self.target.rest.meta.clone();
        let source = self.source.rest.meta.clone();
        macro_rules! same_second {
            ($changed:ident: $($value:ident),*) => {
                if target.$changed == source.$changed {
                    $(let value = target.$value.clone();
                    set(&mut self.used, &mut self.expected.rest.meta.$value, value, Rule::SettingInSameSecond);)*
                }
            };
        }
        same_second!(name_changed: name);
        same_second!(description_changed: description);
        same_second!(default_user_name_changed: default_user_name);
        same_second!(recycle_bin_changed: recycle_bin_enabled, recycle_bin);
        same_second!(entry_templates_group_changed: entry_templates_group);
        same_second!(settings_changed: colour);
        let is_there = |own: &Value<Uuid>| {
            own.get()
                .is_some_and(|group| self.expected.groups.contains_key(&group))
        };
        let meta = &self.expected.rest.meta;
        let bin = [&target.recycle_bin, &source.recycle_bin];
        let bin = bin.into_iter().find(|own| is_there(own)).cloned();
        let is_gone = !is_there(&meta.recycle_bin);
        let is_source_newer = source.recycle_bin_changed.get() > target.recycle_bin_changed.get();
        let newer = if is_source_newer { &source } else { &target };
        if !is_there(&newer.recycle_bin) {
            let own = &mut self.expected.rest.meta;
            let (changed, is_enabled) = (&newer.recycle_bin_changed, &newer.recycle_bin_enabled);
            let rule = Rule::ChosenGroupMissing;
            set(
                &mut self.used,
                &mut own.recycle_bin_changed,
                changed.clone(),
                rule,
            );
            set(
                &mut self.used,
                &mut own.recycle_bin_enabled,
                is_enabled.clone(),
                rule,
            );
        }
        if is_gone {
            let own = &mut self.expected.rest.meta.recycle_bin;
            let bin = bin.unwrap_or_default();
            set(&mut self.used, own, bin, Rule::ChosenGroupMissing);
        }
        macro_rules! not_merged {
            ($($value:ident),*) => {
                $(let value = target.$value.clone();
                set(&mut self.used, &mut self.expected.rest.meta.$value, value, Rule::SettingsNotMerged);)*
            };
        }
        not_merged!(
            maintenance_history_days,
            master_key_change_recommended,
            master_key_change_forced,
            memory_protection,
            history_max_items,
            history_max_size
        );
        self.data();
    }

    fn data(&mut self) {
        let items = |flat: &Flat| {
            let data = flat.rest.meta.custom_data.iter();
            let items = data.flat_map(|data| data.items.clone());
            let items = items.map(|item| (item.key.clone(), item));
            items.collect::<BTreeMap<_, _>>()
        };
        let (target, source) = (items(&self.target), items(&self.source));
        let Some(data) = &mut self.expected.rest.meta.custom_data else {
            return;
        };
        let settings = [&self.target, &self.source].map(|own| &own.rest.meta.settings_changed);
        let is_source_newer = settings[1].get() > settings[0].get();
        for item in &mut data.items {
            let (Some(target), Some(source)) = (target.get(&item.key), source.get(&item.key))
            else {
                continue;
            };
            let time = target.last_modified.get();
            if time != source.last_modified.get() {
                continue;
            }
            if time.is_some() {
                set(&mut self.used, item, target.clone(), Rule::DataInSameSecond);
            } else {
                let newer = if is_source_newer { source } else { target };
                set(&mut self.used, item, newer.clone(), Rule::DataWithoutTime);
            }
        }
    }
}
