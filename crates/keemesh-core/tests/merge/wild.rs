//! What holds for every merge, tried with small databases in unusual states
//! (SYNC-23).

use std::collections::BTreeMap;

use keemesh_core::{
    merge::checksum,
    model::{Database, EntryVersion, Unknown, Value},
};

use crate::{
    checks::{assert_same, changed, merged},
    contents::numbers_of_unknown,
    lacking::{bare, filled},
    properties::{Seed, come_to_rest, normal, seeds, sync},
    small::{Kind, Small},
    ties::is_other_unknown,
};

/// Two versions with the same few objects.
///
/// In some of these states both directions of a merge cannot be compared, or the
/// second merge still changes the icon of something:
///
/// * without times there are ties that nothing can settle,
/// * a side can still refer to an icon that it has deleted itself. The reference goes
///   with the icon of the other side, and the next time it is only missing,
/// * an entry that came back after its deletion gets a later time. Its version with the
///   old time is then another form of an earlier version,
/// * without a history, an earlier version of a side is missing the next time, and the
///   current one of the same second is its only other form,
/// * a side can have two versions of one second that differ in nothing but the icon and
///   what a file can lack. Only if the icon is gone, one is a fuller form of the other.
/// * an entry can have the content of its current version in the history as well. If it
///   came back after its deletion, its later time can be the one of that version, or
///   the next merge takes the place of that one from the current version.
///
/// There this only shows that nothing is lost and that both come to rest.
#[test]
fn two_small_databases() {
    let (mut all, mut compared) = (0, 0);
    for seed in seeds(3000) {
        let _named = Seed(seed);
        let kind = Kind::of(seed);
        let mut small = Small::new(seed, kind);
        let local = small.database();
        let remote = small.variant(&local);
        let is_odd = kind.is_odd() || [&local, &remote].into_iter().any(has_two_forms);
        all += 1;
        if !is_odd {
            merged(&local, &remote);
            compared += 1;
        }
        for (device, target) in [(&local, &remote), (&remote, &local)] {
            let most = 1 + usize::from(is_odd);
            come_to_rest(&mut [device.clone()], &mut target.clone(), most);
        }
    }
    println!("{compared} of {all}");
}

/// Whether an entry has two versions of one second that differ, but in nothing except
/// the icon and what a file can lack, or an earlier version with the same content as
/// the current one.
fn has_two_forms(database: &Database) -> bool {
    let sum = |version: &EntryVersion| *checksum(version).unwrap().as_bytes();
    let common = |version: &EntryVersion| {
        let mut common = bare(version);
        common.custom_icon = Value::Absent;
        sum(&common)
    };
    database.entries().any(|entry| {
        let current = common(&entry.current);
        let mut forms = BTreeMap::new();
        let mut versions = entry.earlier_versions().iter();
        versions.any(|version| {
            let (form, common) = (sum(version), common(version));
            let known = *forms.entry((changed(version), common)).or_insert(form);
            common == current || known != form
        })
    })
}

/// Unknown elements of the lists and the settings can be in another order at the target,
/// which is no reason to write it.
fn take_order(target: &mut Database, device: &Database) {
    let take = |own: &mut Unknown, other: &Unknown| {
        let has_same_size = numbers_of_unknown(own) == numbers_of_unknown(other);
        if has_same_size && !is_other_unknown(own, other) {
            own.clone_from(other);
        }
    };
    take(&mut target.meta.unknown, &device.meta.unknown);
    let lists = target.deleted_objects.as_mut();
    if let Some((own, other)) = lists.zip(device.deleted_objects.as_ref()) {
        take(&mut own.unknown, &other.unknown);
    }
    let lists = target.meta.custom_icons.as_mut();
    if let Some((own, other)) = lists.zip(device.meta.custom_icons.as_ref()) {
        take(&mut own.unknown, &other.unknown);
        for icon in &mut own.icons {
            let other = icon.uuid.and_then(|uuid| device.meta.custom_icon(uuid));
            if let Some(other) = other {
                take(&mut icon.unknown, &other.unknown);
            }
        }
    }
}

/// Up to four devices with one target, in any order. In the end all have the
/// same, and nobody writes any more.
#[test]
fn small_databases_of_several_devices() {
    for seed in seeds(1500) {
        let _named = Seed(seed);
        let mut small = Small::new(seed, Kind::of(seed));
        let old = small.database();
        let count = 2 + small.maker.below(3);
        let mut devices: Vec<Database> = (0..count).map(|_| small.variant(&old)).collect();
        let mut target = small.variant(&old);
        for _ in 0..small.maker.below(8) {
            let number = small.maker.below(count);
            sync(&mut devices[number], &mut target);
        }
        come_to_rest(&mut devices, &mut target, 5);
        for (number, device) in devices.iter().enumerate() {
            let mut full = filled(&target, device);
            take_order(&mut full, device);
            let what = format!("device {number}");
            assert_same(&normal(device), &normal(&full), &what);
        }
    }
}
