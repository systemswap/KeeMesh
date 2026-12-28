//! The time of the latest change in a database (SYNC-24).

use keemesh_core::model::{CustomData, Database, Entry, Group, Meta, Time, Times, Value};
use keemesh_sync::target::Moment;

/// The latest time at which anything was changed, moved or deleted. The times at
/// which entries expire do not count, and neither do those of the last use.
///
/// Everything counts that decides a merge. An earlier version from the future
/// would win as soon as somebody takes it back.
pub(super) fn latest_change(database: &Database) -> Option<Moment> {
    let groups = database.groups().filter_map(of_group);
    let entries = database.entries().filter_map(of_entry);
    let deleted = database.deleted_objects.iter();
    let deleted = deleted.flat_map(|list| &list.objects);
    let deleted = deleted.filter_map(|object| object.deleted.get());
    let latest = groups.chain(entries).chain(deleted).max();
    let latest = latest.max(of_meta(&database.meta))?;
    latest.to_unix().map(Moment::from_seconds)
}

fn of_group(group: &Group) -> Option<Time> {
    of_times(group.times.as_ref()).max(of_custom_data(group.custom_data.as_ref()))
}

fn of_entry(entry: &Entry) -> Option<Time> {
    let versions = entry.versions().filter_map(|version| {
        of_times(version.times.as_ref()).max(of_custom_data(version.custom_data.as_ref()))
    });
    versions.max()
}

fn of_times(times: Option<&Times>) -> Option<Time> {
    let times = times?;
    times.last_modified.get().max(times.location_changed.get())
}

fn of_custom_data(data: Option<&CustomData>) -> Option<Time> {
    let items = data?.items.iter();
    items.filter_map(|item| item.last_modified.get()).max()
}

fn of_meta(meta: &Meta) -> Option<Time> {
    let times = [
        &meta.settings_changed,
        &meta.name_changed,
        &meta.description_changed,
        &meta.default_user_name_changed,
        &meta.master_key_changed,
        &meta.recycle_bin_changed,
        &meta.entry_templates_group_changed,
    ];
    let icons = meta.custom_icons.iter().flat_map(|icons| &icons.icons);
    let icons = icons.filter_map(|icon| icon.last_modified.get());
    let times = times.into_iter().filter_map(Value::get);
    times
        .chain(icons)
        .max()
        .max(of_custom_data(meta.custom_data.as_ref()))
}

#[cfg(test)]
mod tests {
    use keemesh_core::{
        edit,
        model::{CustomDataItem, CustomIcon, CustomIcons, DeletedObject, DeletedObjects, Uuid},
    };

    use super::*;

    const START: i64 = 1_000_000_000;

    fn time(seconds: i64) -> Time {
        Time::from_unix(seconds).unwrap()
    }

    fn database() -> Database {
        let start = time(START);
        let mut database = edit::new_database("Example", "Example", start).unwrap();
        let version = edit::new_entry(&database).unwrap();
        let top = database.root.uuid;
        edit::add_entry(&mut database, top, version, start).unwrap();
        database
    }

    fn data(time: Value<Time>) -> Option<CustomData> {
        let item = CustomDataItem {
            last_modified: time,
            ..CustomDataItem::default()
        };
        let items = vec![item];
        Some(CustomData {
            items,
            ..CustomData::default()
        })
    }

    #[test]
    fn every_time_of_a_change_counts() {
        type Change = fn(&mut Database, Value<Time>);
        let changes: [Change; 19] = [
            |it, time| it.root.times.as_mut().unwrap().last_modified = time,
            |it, time| it.root.times.as_mut().unwrap().location_changed = time,
            |it, time| it.root.custom_data = data(time),
            |it, time| {
                let times = &mut it.root.entries[0].current.times;
                times.as_mut().unwrap().last_modified = time;
            },
            |it, time| {
                let times = &mut it.root.entries[0].current.times;
                times.as_mut().unwrap().location_changed = time;
            },
            |it, time| it.root.entries[0].current.custom_data = data(time),
            |it, time| {
                let entry = &mut it.root.entries[0];
                let mut version = entry.current.clone();
                version.times.as_mut().unwrap().last_modified = time;
                entry.history.get_or_insert_default().versions = vec![version];
            },
            |it, time| {
                let object = DeletedObject {
                    uuid: Uuid::from_bytes([1; 16]),
                    deleted: time,
                    unknown: keemesh_core::model::Unknown::default(),
                };
                let objects = vec![object];
                it.deleted_objects = Some(DeletedObjects {
                    objects,
                    ..DeletedObjects::default()
                });
            },
            |it, time| it.meta.settings_changed = time,
            |it, time| it.meta.name_changed = time,
            |it, time| it.meta.description_changed = time,
            |it, time| it.meta.default_user_name_changed = time,
            |it, time| it.meta.master_key_changed = time,
            |it, time| it.meta.recycle_bin_changed = time,
            |it, time| it.meta.entry_templates_group_changed = time,
            |it, time| it.meta.custom_data = data(time),
            |it, time| {
                let icon = CustomIcon {
                    last_modified: time,
                    ..CustomIcon::default()
                };
                let icons = vec![icon];
                it.meta.custom_icons = Some(CustomIcons {
                    icons,
                    ..CustomIcons::default()
                });
            },
            // A group and an entry further down.
            |it, time| {
                let mut group = it.root.clone();
                group.times.as_mut().unwrap().last_modified = time;
                it.root.groups = vec![group];
            },
            |it, time| {
                let mut group = it.root.clone();
                let times = &mut group.entries[0].current.times;
                times.as_mut().unwrap().last_modified = time;
                it.root.groups = vec![group];
            },
        ];
        assert_eq!(
            latest_change(&database()),
            Some(Moment::from_seconds(START))
        );
        for (number, change) in changes.into_iter().enumerate() {
            let mut database = database();
            change(&mut database, Value::Known(time(START + 5)));
            let expected = Moment::from_seconds(START + 5);
            assert_eq!(latest_change(&database), Some(expected), "{number}");
        }
    }

    #[test]
    fn expiry_and_use_are_no_changes() {
        let mut database = database();
        let times = database.root.entries[0].current.times.as_mut().unwrap();
        times.expiry = Value::Known(time(START + 5));
        times.last_accessed = Value::Known(time(START + 5));
        assert_eq!(latest_change(&database), Some(Moment::from_seconds(START)));
    }
}
