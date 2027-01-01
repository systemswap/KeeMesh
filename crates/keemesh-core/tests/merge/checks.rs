//! Merges two versions and checks what has to hold for every pair (SYNC-23).

use keemesh_core::{
    edit::{GroupProperties, change_group},
    merge::{Changes, Conflict, Merged, ObjectChange, Setting, Side, Subject, merge},
    model::{Database, Entry, EntryVersion, Group, Meta, Time, Times, Unknown, Uuid, Value},
};

use crate::{
    example::{at, database, uuid},
    ties::{Limits, disputed, is_a_group_missing, limits, settle, without_forms},
};

/// A copy of the example with a change.
pub(crate) fn with(change: impl FnOnce(&mut Database)) -> Database {
    let mut database = database();
    change(&mut database);
    database
}

pub(crate) fn times_mut(database: &mut Database, number: u8) -> &mut Times {
    let is_entry = database.entry(uuid(number)).is_some();
    let times = if is_entry {
        &mut database.entry_mut(uuid(number)).unwrap().current.times
    } else {
        &mut database.group_mut(uuid(number)).unwrap().times
    };
    times.as_mut().unwrap()
}

pub(crate) fn rename(database: &mut Database, group: u8, name: &str, now: i64) {
    let mut properties = GroupProperties::of(database.group(uuid(group)).unwrap()).unwrap();
    properties.name = name.into();
    let changed = change_group(database, uuid(group), &properties, at(now));
    assert_eq!(changed, Ok(true));
}

/// The titles of the versions of an entry with the times of their last change
/// in seconds, the current one first.
pub(crate) fn versions(database: &Database, number: u8) -> Vec<(String, Option<i64>)> {
    let entry = database.entry(uuid(number)).unwrap();
    let version = |version: &EntryVersion| (version.title().to_owned(), changed(version));
    entry.versions().map(version).collect()
}

/// When a version was changed, in the seconds of the tests.
pub(crate) fn changed(version: &EntryVersion) -> Option<i64> {
    let time = version.times.as_ref()?.last_modified.get();
    time.map(seconds)
}

pub(crate) fn seconds(time: Time) -> i64 {
    time.seconds().saturating_sub(at(0).seconds())
}

/// The database without the state of the view, which is different on every
/// device.
pub(crate) fn without_view(database: &Database) -> Database {
    let mut database = database.clone();
    database.meta.last_selected_group = Value::Absent;
    database.meta.last_top_visible_group = Value::Absent;
    let mut open: Vec<&mut Group> = vec![&mut database.root];
    while let Some(group) = open.pop() {
        group.expanded = Value::Absent;
        group.last_top_visible_entry = Value::Absent;
        open.extend(&mut group.groups);
    }
    database
}

/// Fails with what is different.
pub(crate) fn assert_same(left: &Database, right: &Database, what: &str) {
    if left != right {
        panic!("{what}: {:?}", differences(left, right));
    }
}

/// Which objects and parts of two databases differ.
pub(crate) fn differences(left: &Database, right: &Database) -> Vec<String> {
    let mut out = Vec::new();
    let mut note = |is_same: bool, what: String| {
        if !is_same {
            out.push(what);
        }
    };
    note(left.meta == right.meta, "meta".into());
    note(
        left.meta.custom_data == right.meta.custom_data,
        format!(
            "{:?} and {:?}",
            left.meta.custom_data, right.meta.custom_data
        ),
    );
    note(
        left.meta.custom_icons == right.meta.custom_icons,
        "icons".into(),
    );
    note(
        left.meta.unknown == right.meta.unknown,
        "unknown of meta".into(),
    );
    note(
        left.deleted_objects == right.deleted_objects,
        "records".into(),
    );
    note(left.root_unknown == right.root_unknown, "root".into());
    note(left.unknown == right.unknown, "document".into());
    for group in left.groups() {
        let uuid = group.uuid;
        let Some(other) = right.group(uuid) else {
            note(false, format!("group {uuid:?} is missing"));
            continue;
        };
        let entries =
            |group: &Group| -> Vec<Uuid> { group.entries.iter().map(Entry::uuid).collect() };
        let groups =
            |group: &Group| -> Vec<Uuid> { group.groups.iter().map(|group| group.uuid).collect() };
        note(
            entries(group) == entries(other),
            format!("entries in {uuid:?}"),
        );
        note(
            groups(group) == groups(other),
            format!("groups in {uuid:?}"),
        );
        note(group.times == other.times, format!("times of {uuid:?}"));
        note(
            group.unknown == other.unknown,
            format!("unknown of {uuid:?}"),
        );
        note(
            group.previous_parent == other.previous_parent,
            format!("previous of {uuid:?}"),
        );
        let alone = |group: &Group| Group {
            entries: Vec::new(),
            groups: Vec::new(),
            times: None,
            previous_parent: Value::Absent,
            unknown: Unknown::default(),
            ..group.clone()
        };
        let (own, others) = (alone(group), alone(other));
        note(own == others, format!("{own:?} and {others:?}"));
        for entry in &group.entries {
            let uuid = entry.uuid();
            let Some(other) = right.entry(uuid) else {
                note(false, format!("entry {uuid:?} is missing"));
                continue;
            };
            note(
                entry.current == other.current,
                format!("current of {uuid:?}"),
            );
            let times = |entry: &Entry| -> Vec<_> {
                let versions = entry.versions().map(|version| {
                    let times = version.times.as_ref();
                    times.map(|times| {
                        times
                            .last_modified
                            .get()
                            .map(|time| time.seconds().saturating_sub(at(0).seconds()))
                    })
                });
                versions.collect()
            };
            let (own, others) = (times(entry), times(other));
            note(
                entry.history == other.history,
                format!("history of {uuid:?}: {own:?} {others:?}"),
            );
        }
    }
    let count = |database: &Database| (database.groups().count(), database.entries().count());
    note(
        count(left) == count(right),
        format!("{:?} {:?} objects", count(left), count(right)),
    );
    out
}

/// Merges and checks what holds for every pair.
///
/// What both sides have changed in the same second comes from the remote one, and
/// only there the direction makes a difference. The ties are settled for the
/// checks, see `ties`: that must not change the result.
pub(crate) fn merged(local: &Database, remote: &Database) -> Merged {
    let merged = merge(local, remote).unwrap();
    let is_a_group_missing = |conflict: &Conflict| {
        let chosen = match conflict.subject {
            Subject::Setting(Setting::RecycleBin) => Meta::recycle_bin,
            Subject::Setting(Setting::EntryTemplates) => Meta::entry_templates_group,
            _ => return false,
        };
        let groups = [local, remote].map(|side| chosen(&side.meta));
        is_a_group_missing(groups, &merged.database)
    };
    assert_no_smaller_limit(&merged, local, remote);
    let general = Conflict {
        subject: Subject::Setting(Setting::General),
        discarded: Side::Remote,
    };
    let is_expected = |own: &Conflict| {
        let is_known = *own == general || is_a_group_missing(own);
        own.discarded == Side::Local || is_known
    };
    let conflicts = &merged.log.conflicts;
    assert!(conflicts.iter().all(is_expected), "{conflicts:?}");
    assert!(!merged.is_remote_complete || merged.remote.is_empty());
    assert_nothing_more(&merged.database, remote, Direction::Same);

    let settled = settle(local, remote, &merged.database);
    let without_ties = in_both_directions(&settled.local, &settled.remote);
    // An item without a time is named although the settings decide about it.
    let is_left = |conflict: &Conflict| {
        matches!(conflict.subject, Subject::CustomData(_)) || is_a_group_missing(conflict)
    };
    let conflicts = &without_ties.log.conflicts;
    assert!(conflicts.iter().all(is_left), "{conflicts:?}");
    // What was changed after the deletion of an icon keeps it. If that was a tie, the
    // change is a second earlier in the settled database.
    let kept = [&merged, &without_ties].map(|merged| {
        let mut icons = disputed(local, remote);
        icons.retain(|icon| merged.database.meta.custom_icon(*icon).is_some());
        icons
    });
    // The move that is left if the other one is not possible has an earlier time
    // in the settled database.
    let has_other_move = settled.has_moves && !merged.log.discarded_moves.is_empty();
    if kept[0] == kept[1] && !has_other_move && !settled.has_disputed_group {
        let what = "a tie is not the only reason for a difference";
        let mut both = [&merged.database, &without_ties.database].map(Database::clone);
        if settled.has_references || settled.has_moves {
            both = both.map(|own| without_forms(&own));
        }
        if settled.limits == Limits::Lower {
            both = both.map(without_histories);
        }
        if settled.limits != Limits::Same {
            // The attributes of a limit go where the limit goes. The model does not
            // show whose they are.
            both.iter_mut()
                .for_each(|own| own.meta.unknown = Unknown::default());
        }
        assert_same(&both[0], &both[1], what);
        // With other limits the target has other room for earlier versions.
        assert_eq!(merged.remote.objects, without_ties.remote.objects);
        if settled.limits == Limits::Same {
            assert_eq!(merged.remote, without_ties.remote);
        }
    }
    merged
}

/// A merge never makes a limit for the histories smaller, whatever the target says.
/// If the local settings are newer, they count. The log names a smaller limit of the
/// other side that would have counted otherwise.
fn assert_no_smaller_limit(merged: &Merged, local: &Database, remote: &Database) {
    let [result, own, others] = [&merged.database, local, remote].map(limits);
    let changed = [local, remote].map(|side| side.meta.settings_changed.get());
    for ((result, own), other) in result.into_iter().zip(own).zip(others) {
        let is_newer = changed[0] > changed[1];
        assert_eq!(result, if is_newer { own } else { own.max(other) });
    }
    let is_smaller = others[0] < own[0] || others[1] < own[1];
    let conflict = Conflict {
        subject: Subject::Setting(Setting::General),
        discarded: Side::Remote,
    };
    let is_named = merged.log.conflicts.contains(&conflict);
    assert_eq!(is_named, is_smaller && changed[0] <= changed[1]);
}

fn without_histories(mut database: Database) -> Database {
    let mut open = vec![&mut database.root];
    while let Some(group) = open.pop() {
        group.entries.iter_mut().for_each(|own| own.history = None);
        open.extend(&mut group.groups);
    }
    database
}

/// Merges two sides without ties. The direction makes no difference.
fn in_both_directions(local: &Database, remote: &Database) -> Merged {
    let merged = merge(local, remote).unwrap();
    let back = merge(remote, local).unwrap();
    assert_same(
        &without_view(&merged.database),
        &without_view(&back.database),
        "the direction makes a difference",
    );
    assert_target_needs_less(&back.remote, &merged.local);
    assert_target_needs_less(&merged.remote, &back.local);
    assert_eq!(merged.is_remote_complete, back.local.is_empty());
    assert_eq!(back.is_remote_complete, merged.local.is_empty());
    let result = &merged.database;
    for side in [local, remote] {
        assert_nothing_more(result, side, Direction::Same);
        assert_nothing_more(result, side, Direction::Turned);
    }
    let itself = merge(result, result).unwrap();
    assert!(itself.database == *result);
    merged
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Direction {
    Same,
    Turned,
}

/// Merging the result once more with one of the sides changes nothing.
fn assert_nothing_more(result: &Database, side: &Database, direction: Direction) {
    if direction == Direction::Same {
        let again = merge(result, side).unwrap();
        assert_same(&again.database, result, "a second merge changes something");
        assert!(again.local.is_empty(), "{:?}", again.local);
    } else {
        let again = merge(side, result).unwrap();
        assert_same(
            &without_view(&again.database),
            &without_view(result),
            "the second merge in the other direction",
        );
        assert!(again.remote.is_empty(), "{:?}", again.remote);
    }
}

/// The same side needs at most as much as the target as it needs as the local
/// one: some of what it lacks is no reason to write the file there.
fn assert_target_needs_less(target: &Changes, local: &Changes) {
    let is_needed = |change: &ObjectChange| local.objects.contains(change);
    assert!(target.objects.iter().all(is_needed), "{target:?} {local:?}");
    assert!(local.others || !target.others, "{target:?} {local:?}");
}
