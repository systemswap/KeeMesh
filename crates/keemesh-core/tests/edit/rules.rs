//! The rules that hold for every change of a database, whatever the database
//! looks like. They are checked from outside, without knowing how the core
//! does it.

use std::collections::{BTreeMap, BTreeSet};

use keemesh_core::{
    Error,
    edit::{estimated_size, is_same_content},
    error::EditProblem,
    model::{Database, EntryVersion, Group, Time, Times, Uuid, Value},
};

use crate::{
    example::{as_understood, reopened},
    objects::{Object, Objects},
    steps::{Kind, Step},
};

fn known(time: Option<&Value<Time>>) -> Option<Time> {
    time.and_then(Value::get)
}

/// No time and no counter ever goes back.
fn assert_no_step_back(before: &Object, after: &Object) {
    let default = Times::default();
    let (before, after) = (
        before.times().unwrap_or(&default),
        after.times().unwrap_or(&default),
    );
    assert_eq!(before.created, after.created);
    let times: [fn(&Times) -> &Value<Time>; 3] = [
        |times| &times.last_modified,
        |times| &times.last_accessed,
        |times| &times.location_changed,
    ];
    for time in times {
        assert!(known(Some(time(before))) <= known(Some(time(after))));
    }
    assert!(before.usage_count.get() <= after.usage_count.get());
}

/// The time is new: not before the clock and behind the one before.
fn assert_new(before: Option<Time>, after: Option<Time>, now: Time) {
    let after = after.unwrap();
    assert!(after >= now && before.is_none_or(|before| after > before));
}

/// What the limits of the history allow, by their description: too many or
/// too large versions, only the oldest ones go, and the last one goes only if
/// one of the limits is zero. No earlier version can be newer than the one that
/// has replaced it, which is `newest`.
fn assert_limits(
    database: &Database,
    all: &[EntryVersion],
    kept: &[EntryVersion],
    newest: &EntryVersion,
) {
    let items = database.meta.history_max_items();
    let max_size = database.meta.history_max_size();
    let fits = |versions: &[&EntryVersion]| {
        let size: u64 = versions.iter().map(|version| estimated_size(version)).sum();
        let count = u64::try_from(versions.len()).unwrap();
        let is_last = count == 1 && max_size != Some(0);
        items.is_none_or(|limit| count <= limit)
            && (is_last || max_size.is_none_or(|limit| size <= limit))
    };
    let has_history = items != Some(0) && max_size != Some(0);
    assert!(all.is_empty() || !has_history || !kept.is_empty());
    let mut rest: Vec<&EntryVersion> = kept.iter().collect();
    assert!(fits(&rest), "more than the limits allow");
    // Which ones are gone. The others are still in their order.
    let mut kept = kept.iter().peekable();
    let gone = all
        .iter()
        .filter(|version| kept.next_if_eq(version).is_none());
    let gone: Vec<&EntryVersion> = gone.collect();
    assert_eq!(gone.len() + rest.len(), all.len(), "something was changed");
    let time = |version: &EntryVersion| known(version.times.as_ref().map(|t| &t.last_modified));
    let latest = time(newest);
    let newest = gone.iter().max_by_key(|version| time(version));
    if let Some(newest) = newest {
        let kept = rest.iter().filter_map(|version| time(version)).min();
        // One without a possible time counts like its neighbour.
        let is_known = |version| time(version).is_some_and(|time| latest.is_none_or(|l| time <= l));
        let all_known = all.iter().all(is_known);
        let is_older = kept.is_none() || time(newest) <= kept;
        assert!(!all_known || is_older, "a newer one went first");
        if all_known {
            rest.push(newest);
            assert!(!fits(&rest), "more went than was necessary");
        }
    }
}

/// A new version without a new reference to an icon that is not there.
fn without_missing_icon(
    database: &Database,
    current: &EntryVersion,
    wanted: &EntryVersion,
) -> EntryVersion {
    let mut wanted = wanted.clone();
    let icon = wanted.custom_icon();
    let is_missing = icon.is_some_and(|icon| database.meta.custom_icon(icon).is_none());
    if is_missing && icon != current.custom_icon() {
        wanted.custom_icon = Value::Absent;
    }
    wanted
}

/// Whether a version has the content that was wanted for an entry, as a file
/// will hold it. The wanted one can be an earlier version of a damaged file
/// that has another identifier; the entry keeps its own. The attributes of a
/// value that is gone have no place in a file, and which of the times are
/// there is not up to the content.
///
/// An earlier version of a damaged file can also have a history inside it,
/// which does not become a part of the current one. Without another history
/// the reader takes it for the one of the entry, and what is left of the
/// version is what was wanted.
fn has_content(
    before: &Database,
    entry: Uuid,
    wanted: &EntryVersion,
    found: &EntryVersion,
) -> bool {
    if is_same_content(found, wanted).unwrap() {
        return true;
    }
    let mut other = before.clone();
    let changed = other.entry_mut(entry).unwrap();
    changed.history = None;
    let current = &mut changed.current;
    let mut wanted = wanted.clone();
    wanted.uuid = entry;
    wanted.previous_parent = current.previous_parent.clone();
    let times = wanted.times.take().unwrap_or_default();
    wanted.times = Some(Times {
        expiry: times.expiry,
        expires: times.expires,
        unknown: times.unknown,
        ..current.times.clone().unwrap_or_default()
    });
    *current = wanted;
    is_same_content(found, &as_understood(&other).entry(entry).unwrap().current).unwrap()
}

/// Checks one change against what it was meant to do. No two objects of the
/// database have the same identifier.
pub(crate) fn check(before: &Database, after: &Database, step: &Step, now: Time) {
    let repeated = Error::Edit(EditProblem::RepeatedIdentifier);
    assert_ne!(step.result, Err(repeated), "nothing is there twice");
    if !matches!(step.result, Ok(true)) {
        assert!(before == after, "a change that was none");
        if let Kind::Content(entry, Some(wanted)) = &step.kind
            && let Ok(false) = step.result
        {
            let current = &before.entry(*entry).unwrap().current;
            let wanted = without_missing_icon(before, current, wanted);
            assert!(has_content(before, *entry, &wanted, current));
        }
        return;
    }
    assert!(before != after);
    let (old, new) = (Objects::of(before), Objects::of(after));
    check_objects(&old, &new, step, now);
    check_records(before, after, &old, step, now);
    match &step.kind {
        Kind::Content(entry, wanted) => {
            let (old, new) = (before.entry(*entry).unwrap(), after.entry(*entry).unwrap());
            let wanted = wanted.as_deref().unwrap();
            let wanted = without_missing_icon(before, &old.current, wanted);
            assert!(has_content(before, *entry, &wanted, &new.current));
            let mut all = old.earlier_versions().to_vec();
            all.push(old.current.clone());
            let kept = new.earlier_versions();
            assert_limits(after, &all, kept, &old.current);
            assert!(
                kept.is_empty() || kept.last() == all.last(),
                "just replaced"
            );
        }
        Kind::History(entry) => {
            let (old, new) = (before.entry(*entry).unwrap(), after.entry(*entry).unwrap());
            let mut old = old.earlier_versions().iter();
            assert!(
                new.earlier_versions()
                    .iter()
                    .all(|version| old.any(|own| own == version))
            );
            let kept = new.earlier_versions();
            assert_limits(after, kept, kept, &new.current);
        }
        Kind::Properties(group) => {
            // Nothing unknown is lost but the attributes of values that are
            // gone, which have no place in a file.
            let mut expected = after.clone();
            let old = before.group(*group).unwrap();
            expected.group_mut(*group).unwrap().unknown = old.unknown.clone();
            assert!(reopened(&expected).root == reopened(after).root);
        }
        Kind::IconsGone(icons, replacement) => {
            let mut expected = before.clone();
            replace_icons(&mut expected.root, icons, *replacement);
            assert!(reopened(&expected).root == reopened(after).root);
        }
        Kind::Limits => {
            for entry in after.entries() {
                let old = before.entry(entry.uuid()).unwrap();
                let kept = entry.earlier_versions();
                assert_limits(after, old.earlier_versions(), kept, &old.current);
            }
        }
        _ => {}
    }
    // What belongs to nobody stays in any case.
    assert!(before.meta.custom_data == after.meta.custom_data);
    assert!(before.meta.unknown == after.meta.unknown);
    assert!(before.unknown == after.unknown);
    if !matches!(step.kind, Kind::Icon | Kind::IconsGone(..)) {
        assert!(before.meta.custom_icons == after.meta.custom_icons);
    }
}

/// Replaces every reference to one of the icons.
fn replace_icons(group: &mut Group, icons: &[Uuid], replacement: Option<Uuid>) {
    let replace = |icon: &mut Value<Uuid>| {
        if icon.get().is_some_and(|icon| icons.contains(&icon)) {
            *icon = replacement.map_or(Value::Absent, Value::Known);
        }
    };
    replace(&mut group.custom_icon);
    for entry in &mut group.entries {
        replace(&mut entry.current.custom_icon);
        let history = entry.history.iter_mut();
        let versions = history.flat_map(|history| &mut history.versions);
        versions.for_each(|version| replace(&mut version.custom_icon));
    }
    for group in &mut group.groups {
        replace_icons(group, icons, replacement);
    }
}

/// Nothing appears, disappears, moves or changes without a reason.
fn check_objects(old: &Objects, new: &Objects, step: &Step, now: Time) {
    let gone: BTreeSet<Uuid> = match &step.kind {
        Kind::Gone(gone) => gone.iter().copied().collect(),
        _ => BTreeSet::new(),
    };
    for uuid in &gone {
        assert!(!new.objects.contains_key(uuid));
    }
    let is_new = |uuid: &Uuid| !old.objects.contains_key(uuid);
    let added: Vec<&Uuid> = new.objects.keys().filter(|uuid| is_new(uuid)).collect();
    match &step.kind {
        Kind::Added(uuid) => assert_eq!(added, uuid.iter().collect::<Vec<_>>()),
        // The recycle bin, if there was none.
        Kind::Place(object) if step.name == "delete" => {
            assert!(added.len() <= 1);
            assert!(added.iter().all(|bin| new.parents[object] == **bin));
        }
        _ => assert!(added.is_empty()),
    }
    let target = match step.kind {
        Kind::Place(object) => Some(object),
        _ => None,
    };
    for (uuid, before) in old.objects.iter().filter(|(uuid, _)| !gone.contains(uuid)) {
        let after = new.objects.get(uuid).expect("an object is lost");
        assert_no_step_back(before, after);
        if target != Some(*uuid) {
            assert_eq!(old.parents.get(uuid), new.parents.get(uuid));
        }
        check_object(*uuid, before, after, (old, new), step, now);
    }
    // The order of all others.
    let stays = |uuid: &&Uuid| target != Some(**uuid) && !is_new(uuid) && !gone.contains(uuid);
    for (group, children) in &old.children {
        let Some(others) = new.children.get(group) else {
            continue;
        };
        for (before, after) in children.iter().zip(others) {
            assert!(before.iter().filter(stays).eq(after.iter().filter(stays)));
        }
    }
}

fn check_object(
    uuid: Uuid,
    before: &Object,
    after: &Object,
    (old, new): (&Objects, &Objects),
    step: &Step,
    now: Time,
) {
    let time = |object: &Object, get: fn(&Times) -> &Value<Time>| known(object.times().map(get));
    match &step.kind {
        Kind::Content(entry, _) | Kind::History(entry) if *entry == uuid => {
            assert_new(
                time(before, |times| &times.last_modified),
                time(after, |times| &times.last_modified),
                now,
            );
            let (mut before, mut after) = (before.clone(), after.clone());
            assert!(before.previous_parent_mut() == after.previous_parent_mut());
        }
        Kind::Properties(group) if *group == uuid => {
            assert_new(
                time(before, |times| &times.last_modified),
                time(after, |times| &times.last_modified),
                now,
            );
            let (Object::Group(before), Object::Group(after)) = (before, after) else {
                panic!("a group became an entry");
            };
            assert!(before.custom_data == after.custom_data);
        }
        Kind::Place(object) if *object == uuid => {
            assert_new(
                time(before, |times| &times.location_changed),
                time(after, |times| &times.location_changed),
                now,
            );
            let (mut before, mut after) = (before.clone(), after.clone());
            let parents = (old.parents[&uuid], new.parents[&uuid]);
            if parents.0 != parents.1 {
                assert_eq!(after.previous_parent_mut().get(), Some(parents.0));
                *before.previous_parent_mut() = Value::Absent;
                *after.previous_parent_mut() = Value::Absent;
            }
            before.times_mut().get_or_insert_default().location_changed = Value::Absent;
            after.times_mut().get_or_insert_default().location_changed = Value::Absent;
            assert!(before == after);
        }
        // The whole tree is compared for it.
        Kind::IconsGone(..) => {}
        Kind::Limits => {
            let (mut before, mut after) = (before.clone(), after.clone());
            for object in [&mut before, &mut after] {
                if let Object::Entry(entry) = object
                    && let Some(history) = &mut entry.history
                {
                    history.versions.clear();
                }
            }
            assert!(before == after);
        }
        _ => assert!(before == after),
    }
}

/// Every object that is gone for good has one record, which is later than its
/// last change. The other records stay.
fn check_records(before: &Database, after: &Database, old: &Objects, step: &Step, now: Time) {
    let records = |database: &Database| {
        let mut out = BTreeMap::new();
        let objects = database.deleted_objects.iter().flat_map(|all| &all.objects);
        for object in objects {
            let twice = out.insert(object.uuid, object.deleted.get());
            assert!(twice.is_none(), "two records for the same object");
        }
        out
    };
    let (mut before_, mut after_) = (records(before), records(after));
    let gone = match &step.kind {
        Kind::Gone(gone) | Kind::IconsGone(gone, _) => gone.as_slice(),
        _ => &[],
    };
    let gone: BTreeSet<Uuid> = gone.iter().copied().collect();
    for uuid in gone {
        let time = after_.remove(&uuid).expect("a record");
        assert!(time >= Some(now) && time >= before_.remove(&uuid).flatten());
        if let Some(object) = old.objects.get(&uuid) {
            assert!(time > known(object.times().map(|times| &times.last_modified)));
            assert!(time > known(object.times().map(|times| &times.location_changed)));
        } else {
            let icon = before.meta.custom_icon(uuid).unwrap();
            assert!(time > icon.last_modified.get());
            assert!(after.meta.custom_icon(uuid).is_none());
        }
    }
    assert_eq!(before_, after_);
}
