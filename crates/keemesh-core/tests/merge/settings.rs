//! The settings of the database (SYNC-20).

use keemesh_core::{
    edit::{delete_permanently, set_entry_templates_group, set_recycle_bin},
    merge::{Conflict, Log, Merged, Setting, Side, Subject, merge},
    model::{CustomData, CustomDataItem, Database, MemoryProtection, Meta, Uuid, Value},
};

use crate::{
    checks::{merged, seconds, with},
    example::{at, database, uuid},
    properties::{come_to_rest, normal},
};

fn meta(change: impl FnOnce(&mut Meta)) -> Database {
    with(|own| change(&mut own.meta))
}

fn text(text: &Option<keemesh_core::secret::SharedText>) -> &str {
    text.as_ref().map_or("", |text| text.expose())
}

/// The setting that a test changes to one of two values, at a time.
type Change = fn(&mut Meta, bool, Value<keemesh_core::model::Time>);
/// Whether the setting has the second value.
type IsSecond = fn(&Meta) -> bool;

const SETTINGS: [(Setting, Change, IsSecond); 6] = [
    (
        Setting::Name,
        |meta, second, time| {
            meta.name = Some(if second { "second" } else { "first" }.into());
            meta.name_changed = time;
        },
        |meta| text(&meta.name) == "second",
    ),
    (
        Setting::Description,
        |meta, second, time| {
            meta.description = Some(if second { "second" } else { "first" }.into());
            meta.description_changed = time;
        },
        |meta| text(&meta.description) == "second",
    ),
    (
        Setting::DefaultUserName,
        |meta, second, time| {
            meta.default_user_name = Some(if second { "second" } else { "first" }.into());
            meta.default_user_name_changed = time;
        },
        |meta| text(&meta.default_user_name) == "second",
    ),
    (
        Setting::RecycleBin,
        |meta, second, time| {
            meta.recycle_bin = uuid(if second { 5 } else { 4 }).into();
            meta.recycle_bin_enabled = second.into();
            meta.recycle_bin_changed = time;
        },
        |meta| meta.recycle_bin() == Some(uuid(5)) && meta.is_recycle_bin_enabled(),
    ),
    (
        Setting::EntryTemplates,
        |meta, second, time| {
            meta.entry_templates_group = uuid(if second { 5 } else { 4 }).into();
            meta.entry_templates_group_changed = time;
        },
        |meta| meta.entry_templates_group() == Some(uuid(5)),
    ),
    (
        Setting::General,
        |meta, second, time| {
            meta.maintenance_history_days = if second { 2 } else { 1 }.into();
            meta.master_key_change_recommended = if second { 7 } else { 8 }.into();
            meta.master_key_change_forced = if second { 9 } else { 10 }.into();
            meta.memory_protection = Some(MemoryProtection {
                notes: second.into(),
                ..MemoryProtection::default()
            });
            meta.settings_changed = time;
        },
        |meta| {
            meta.maintenance_history_days() == 2
                && meta.master_key_change_recommended_after() == Some(7)
                && meta.master_key_change_forced_after() == Some(9)
                && meta.protects("Notes")
        },
    ),
];

#[test]
fn the_newer_settings_count() {
    for (setting, change, is_second) in SETTINGS {
        let first = meta(|meta| change(meta, false, at(10).into()));
        let second = meta(|meta| change(meta, true, at(20).into()));
        let merged = merged(&first, &second);
        assert!(is_second(&merged.database.meta), "{setting:?}");
        assert!(merged.database == second);
        assert!(merged.local.others && merged.local.objects.is_empty());
        assert!(merged.remote.is_empty());
        assert_eq!(merged.log, Log::default());
        // A time that is missing is older than every other one.
        let undated = meta(|meta| change(meta, false, Value::Absent));
        let merged = self::merged(&undated, &second);
        assert!(merged.database == second, "{setting:?}");
    }
}

/// Settings with different times come from different sides.
#[test]
fn every_group_of_settings_has_its_own_time() {
    let mut local = database();
    let mut remote = database();
    for (number, (_, change, _)) in SETTINGS.iter().enumerate() {
        let is_local_newer = number % 2 == 0;
        let time = |is_newer| at(if is_newer { 20 } else { 10 }).into();
        change(&mut local.meta, true, time(is_local_newer));
        change(&mut remote.meta, false, time(!is_local_newer));
    }
    let merged = merged(&local, &remote);
    for (number, (setting, _, is_second)) in SETTINGS.iter().enumerate() {
        let is_second = is_second(&merged.database.meta);
        assert_eq!(is_second, number % 2 == 0, "{setting:?}");
    }
    assert_eq!(merged.log, Log::default());
}

/// Both sides have changed a setting in the same second, or nobody knows when. What
/// is at the target counts, so nobody has to write the file for that, and the log
/// says that the other one is gone.
#[test]
fn settings_with_the_same_time() {
    for (setting, change, is_second) in SETTINGS {
        for time in [at(10).into(), Value::Absent] {
            let first = meta(|meta| change(meta, false, time.clone()));
            let second = meta(|meta| change(meta, true, time.clone()));
            for (local, remote) in [(&first, &second), (&second, &first)] {
                let merged = merged(local, remote);
                assert!(merged.database == *remote, "{setting:?}");
                assert!(merged.local.others && merged.remote.is_empty());
                let (subject, discarded) = (Subject::Setting(setting), Side::Local);
                assert_eq!(merged.log.conflicts, [Conflict { subject, discarded }]);
            }
            assert!(is_second(&second.meta) && !is_second(&first.meta));
        }
    }
}

/// What is selected and unfolded belongs to the device. It is taken from
/// nowhere else and is no reason to write a file.
#[test]
fn the_state_of_the_view_stays_on_its_device() {
    let view = |own: &mut Database, number: u8| {
        own.meta.last_selected_group = uuid(number).into();
        own.meta.last_top_visible_group = uuid(number).into();
        let group = own.group_mut(uuid(2)).unwrap();
        group.expanded = (number == 4).into();
        group.last_top_visible_entry = uuid(number).into();
    };
    let (local, remote) = (with(|own| view(own, 4)), with(|own| view(own, 5)));
    let merged = merged(&local, &remote);
    assert!(merged.database == local);
    assert!(merged.local.is_empty() && merged.remote.is_empty());
    assert_eq!(merged.log, Log::default());
}

/// The limits for the history come from the newer settings, also if they are
/// the stricter ones.
#[test]
fn the_history_follows_the_merged_limits() {
    let strict = with(|own| {
        own.meta.history_max_items = 1.into();
        own.meta.settings_changed = at(20).into();
    });
    let mut long = database();
    let entry = long.entry_mut(uuid(10)).unwrap();
    let history = &mut entry.history.as_mut().unwrap().versions;
    for seconds in [-940, -930, -920] {
        let mut version = history[0].clone();
        version.times.as_mut().unwrap().last_modified = at(seconds).into();
        history.push(version);
    }
    let merged = merged(&strict, &long);
    let versions = merged.database.entry(uuid(10)).unwrap().earlier_versions();
    let times: Vec<_> = versions
        .iter()
        .map(|version| version.times.as_ref().unwrap().last_modified.get())
        .map(|time| time.map(seconds))
        .collect();
    // The version that was replaced last on each side stays on top of that.
    assert_eq!(times, [Some(-950), Some(-920)]);
}

/// When the master key was changed is known only to the side on which that
/// happened. The demand to change it once ends there, too.
#[test]
fn the_master_key() {
    let forced = |forced: bool, changed: i64, settings: i64| {
        meta(|meta| {
            meta.master_key_change_forced_once = forced.into();
            meta.master_key_changed = at(changed).into();
            meta.settings_changed = at(settings).into();
        })
    };
    let result = |merged: Merged| {
        let meta = &merged.database.meta;
        let changed = meta.master_key_changed.get().map(seconds);
        (meta.is_master_key_change_forced_once(), changed)
    };
    let cases = [
        // The demand is as new as the settings.
        (forced(true, 0, 10), forced(false, 0, 5), true, 0),
        (forced(true, 0, 5), forced(false, 0, 10), false, 0),
        // The key was changed after the demand.
        (forced(true, 0, 10), forced(false, 20, 5), false, 20),
        // It was demanded again after the change.
        (forced(true, 0, 30), forced(false, 20, 5), true, 20),
        // Nothing is newer. The demand at the target counts.
        (forced(true, 0, 10), forced(false, 0, 10), false, 0),
        (forced(false, 0, 10), forced(true, 0, 10), true, 0),
    ];
    for (number, (local, remote, is_forced, changed)) in cases.iter().enumerate() {
        let expected = (*is_forced, Some(*changed));
        assert_eq!(result(merged(local, remote)), expected, "{number}");
    }
}

fn data(items: &[(&str, &str, Option<i64>)]) -> Option<CustomData> {
    let items = items.iter().map(|(name, value, time)| CustomDataItem {
        key: Some((*name).into()),
        value: Some((*value).into()),
        last_modified: time.map_or(Value::Absent, |time| at(time).into()),
        ..CustomDataItem::default()
    });
    Some(CustomData {
        items: items.collect(),
        ..CustomData::default()
    })
}

/// Plugins store what they want in the custom data, each under its own name.
#[test]
fn custom_data_is_united_item_by_item() {
    let local = meta(|meta| {
        meta.custom_data = data(&[
            ("same", "1", Some(1)),
            ("newer here", "yes", Some(9)),
            ("newer there", "no", Some(1)),
            ("only here", "1", None),
            ("dated", "no", None),
        ]);
    });
    let remote = meta(|meta| {
        meta.custom_data = data(&[
            ("dated", "yes", Some(1)),
            ("newer there", "yes", Some(9)),
            ("only there", "1", Some(3)),
            ("same", "1", Some(1)),
            ("newer here", "no", Some(1)),
        ]);
    });
    let merged = merged(&local, &remote);
    let items = &merged.database.meta.custom_data.as_ref().unwrap().items;
    let mut found: Vec<_> = items
        .iter()
        .map(|item| (text(&item.key), text(&item.value)))
        .collect();
    found.sort_unstable();
    assert_eq!(
        found,
        [
            ("dated", "yes"),
            ("newer here", "yes"),
            ("newer there", "yes"),
            ("only here", "1"),
            ("only there", "1"),
            ("same", "1"),
        ]
    );
    assert_eq!(merged.log, Log::default());
}

#[test]
fn custom_data_with_the_same_time() {
    let with = |value, time| meta(|meta| meta.custom_data = data(&[("name", value, time)]));
    // Without a time the settings decide, and here they are equally new.
    for time in [Some(1), None] {
        let (left, right) = (with("left", time), with("right", time));
        for (local, remote) in [(&left, &right), (&right, &left)] {
            let merged = merged(local, remote);
            assert!(merged.database == *remote);
            assert!(merged.local.others && merged.remote.is_empty());
            let subject = Subject::CustomData("name".into());
            let discarded = Side::Local;
            assert_eq!(merged.log.conflicts, [Conflict { subject, discarded }]);
        }
    }
    // Of several items with one name the last one counts, as everywhere.
    let twice = meta(|meta| {
        meta.custom_data = data(&[("name", "old", Some(9)), ("name", "left", Some(1))]);
    });
    let items = |database: &Database| database.meta.custom_data.as_ref().unwrap().items.len();
    let merged = merge(&twice, &with("right", Some(1))).unwrap();
    assert_eq!(items(&merged.database), 1);
    assert_eq!(merged.log.conflicts.len(), 1);
}

/// Many items have no time. Then the one from the side whose settings are newer
/// counts, in both directions. Otherwise a change on one device would be undone
/// by the old value of the other one.
#[test]
fn custom_data_without_a_time_follows_the_settings() {
    for (old, new) in [("1", "2"), ("2", "1")] {
        let with = |value, time: i64| {
            meta(|meta| {
                meta.custom_data = data(&[("name", value, None)]);
                meta.settings_changed = at(time).into();
            })
        };
        let merged = merged(&with(old, 10), &with(new, 20));
        let items = &merged.database.meta.custom_data.as_ref().unwrap().items;
        assert_eq!(text(&items[0].value), new);
    }
}

/// The group that the newer settings name is gone on the other side. A recycle
/// bin that is not there would make a normal group of the one that is.
#[test]
fn a_chosen_group_that_is_gone_gives_way_to_the_other_one() {
    type Choose = fn(&mut Database, Uuid, i64) -> keemesh_core::Result<bool>;
    type Chosen = fn(&Meta) -> Option<Uuid>;
    let settings: [(Choose, Chosen); 2] = [
        (
            |own, group, now| set_recycle_bin(own, Some(group), at(now)),
            Meta::recycle_bin,
        ),
        (
            |own, group, now| set_entry_templates_group(own, Some(group), at(now)),
            Meta::entry_templates_group,
        ),
    ];
    for (choose, chosen) in settings {
        let mut old = database();
        choose(&mut old, uuid(4), 1).unwrap();
        let (mut local, mut remote) = (old.clone(), old);
        choose(&mut local, uuid(5), 20).unwrap();
        // As long as the group is there, the newer settings count.
        let both = merged(&local, &remote).database;
        assert_eq!(chosen(&both.meta), Some(uuid(5)));

        delete_permanently(&mut remote, uuid(5), at(30)).unwrap();
        let both = merged(&local, &remote).database;
        assert!(both.group(uuid(5)).is_none());
        assert_eq!(chosen(&both.meta), Some(uuid(4)));
        // The device that has not heard of it yet does not bring it back.
        let again = merged(&local, &both).database;
        assert_eq!(chosen(&again.meta), Some(uuid(4)));
    }
}

/// Only the group comes from the other side: when the recycle bin was set up the last
/// time and whether it is used is newer on this one. So does the original.
#[test]
fn a_recycle_bin_that_is_gone_keeps_its_time() {
    let mut old = database();
    set_recycle_bin(&mut old, Some(uuid(4)), at(1)).unwrap();
    let (mut local, mut remote) = (old.clone(), old);
    set_recycle_bin(&mut local, Some(uuid(5)), at(20)).unwrap();
    local.meta.recycle_bin_enabled = true.into();
    remote.meta.recycle_bin_enabled = false.into();
    delete_permanently(&mut remote, uuid(5), at(30)).unwrap();
    for (local, remote) in [(&local, &remote), (&remote, &local)] {
        let meta = merged(local, remote).database.meta;
        assert_eq!(meta.recycle_bin(), Some(uuid(4)));
        assert_eq!(meta.recycle_bin_changed.get(), Some(at(20)));
        assert!(meta.is_recycle_bin_enabled());
    }
}

/// The newest settings name a group that is gone, those in the middle name none, and
/// only the oldest ones name a group that is there. If the time came along with the group,
/// each of them would win against the next one, and all devices would write for ever.
#[test]
fn three_devices_with_other_recycle_bins_come_to_rest() {
    type Choose = fn(&mut Meta, Uuid, i64);
    let settings: [Choose; 2] = [
        |meta, group, changed| {
            meta.recycle_bin = group.into();
            meta.recycle_bin_changed = at(changed).into();
        },
        |meta, group, changed| {
            meta.entry_templates_group = group.into();
            meta.entry_templates_group_changed = at(changed).into();
        },
    ];
    for choose in settings {
        let chosen = [(uuid(4), 10), (Uuid::ZERO, 20), (uuid(77), 30)];
        let devices = chosen.map(|(group, changed)| {
            let mut device = database();
            choose(&mut device.meta, group, changed);
            device
        });
        for first in 0..3 {
            let mut target = devices[first].clone();
            let mut devices = devices.clone();
            come_to_rest(&mut devices, &mut target, 2);
            for device in &devices {
                assert_eq!(normal(device), normal(&target));
            }
        }
    }
}
