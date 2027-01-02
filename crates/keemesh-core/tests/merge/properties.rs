//! What holds for every merge, tried with random changes on random databases
//! (SYNC-23).

use core::ops::Range;
use std::collections::BTreeMap;

use keemesh_core::{
    kdbx::Attachment,
    merge::{Change, Log, Merged, ObjectKind, checksum, merge},
    model::{
        CustomData, CustomIcons, Database, DeletedObjects, EntryVersion, History, Times, Uuid,
        Value, field_name,
    },
    secret::SecretBytes,
};

use crate::{
    checks::{assert_same, merged, without_view},
    contents::assert_nothing_is_lost,
    example::at,
    lacking::{Lacks, drop_parts, filled},
    maker::Maker,
    steps::Kind,
};

/// The seeds of a test. A long run gives the first one and the number of others.
pub(crate) fn seeds(usual: u64) -> Range<u64> {
    let number = |name: &str| Some(std::env::var(name).ok()?.parse().expect("a number"));
    let first = number("KEEMESH_FIRST_SEED").unwrap_or(0);
    first..first + number("KEEMESH_SEEDS").unwrap_or(usual)
}

/// Names the seed if the test fails, wherever that happens.
pub(crate) struct Seed(pub(crate) u64);

impl Drop for Seed {
    fn drop(&mut self) {
        if std::thread::panicking() {
            println!("the seed is {}", self.0);
        }
    }
}

pub(crate) fn change(maker: &mut Maker, database: &mut Database, count: usize, clock: i64) {
    for _ in 0..count {
        let now = i64::try_from(maker.below(300)).unwrap() + clock;
        // Steps that are not possible change nothing.
        let _ = maker.step(database, at(now));
    }
}

/// Another program has saved the file. It sets the marks for protection in its
/// own way, and no time tells that.
pub(crate) fn save_elsewhere(maker: &mut Maker, database: &mut Database) {
    let (files, fields) = (maker.once_in(2), maker.once_in(2));
    let mut open = vec![&mut database.root];
    while let Some(group) = open.pop() {
        for entry in &mut group.entries {
            let history = entry.history.iter_mut();
            let earlier = history.flat_map(|history| &mut history.versions);
            for version in earlier.chain([&mut entry.current]) {
                for file in &mut version.attachments {
                    let content = file.content.data().expose().to_vec();
                    file.content = Attachment::new(SecretBytes::from(content), files);
                }
                for field in &mut version.fields {
                    field.protected = fields || field.name.expose() == "Password";
                }
            }
        }
        open.extend(&mut group.groups);
    }
}

/// What a program leaves out, in one of its files or in all of them.
fn lacks(maker: &mut Maker) -> Lacks {
    let unknown = maker.once_in(2);
    let newer = !unknown || maker.once_in(2);
    Lacks { unknown, newer }
}

/// How often something happened, to see that the random changes reach all
/// rules.
#[derive(Default)]
struct Counts(BTreeMap<String, usize>);

impl Counts {
    fn add(&mut self, name: impl Into<String>, count: usize) {
        *self.0.entry(name.into()).or_default() += count;
    }

    fn note(&mut self, merged: &Merged) {
        let log = &merged.log;
        self.add("changed on both sides", log.changed_on_both_sides.len());
        let gone = log
            .changed_on_both_sides
            .iter()
            .filter(|both| !both.is_kept);
        self.add("not kept", gone.count());
        self.add("possibly", log.possibly_changed_on_both_sides.len());
        self.add("discarded moves", log.discarded_moves.len());
        for conflict in &log.conflicts {
            let subject = format!("{:?}", conflict.subject);
            let kind = subject.split('(').next().unwrap();
            self.add(format!("conflict {kind}"), 1);
        }
        for kind in [ObjectKind::Entry, ObjectKind::Group] {
            for change in [Change::New, Change::Changed, Change::Moved, Change::Deleted] {
                self.add(
                    format!("{kind:?} {change:?}"),
                    merged.local.count(kind, change),
                );
            }
        }
    }
}

/// Two devices change the same old state, with clocks that are not the same.
#[test]
fn two_devices() {
    let mut counts = Counts::default();
    for seed in seeds(1000) {
        let _named = Seed(seed);
        let mut maker = Maker::new(seed, seed % 2 == 1);
        let old = maker.database(0);
        let mut local = old.clone();
        change(&mut maker, &mut local, 12, 0);
        let mut remote = old.clone();
        change(&mut maker, &mut remote, 12, 100);
        if maker.once_in(4) {
            save_elsewhere(&mut maker, &mut remote);
        }
        if maker.once_in(3) {
            drop_parts(&mut remote, lacks(&mut maker));
        }
        let before = (local.clone(), remote.clone());
        let merged = merged(&local, &remote);
        assert!((&local, &remote) == (&before.0, &before.1));
        assert_nothing_is_lost(&merged, [&local, &remote]);
        counts.note(&merged);
        let with_old = self::merged(&old, &remote);
        assert_nothing_is_lost(&with_old, [&old, &remote]);
        assert!(merge(&old, &old).unwrap().database == old);
    }
    println!("{:#?}", counts.0);
    let rare = counts.0.iter().filter(|(_, count)| **count < 5);
    assert_eq!(rare.collect::<Vec<_>>(), []);
}

/// The groups, entries and icons of which nobody knows when they were changed
/// or moved.
fn undated(database: &Database) -> Vec<Uuid> {
    let changed = |times: Option<&Times>| {
        let times = times?;
        times.last_modified.get().max(times.location_changed.get())
    };
    let groups = database.groups();
    let groups = groups.map(|group| (group.uuid, changed(group.times.as_ref())));
    let entries = database.entries();
    let entries = entries.map(|own| (own.uuid(), changed(own.current.times.as_ref())));
    let icons = database.meta.custom_icons.iter().flat_map(|all| &all.icons);
    let icons = icons.map(|icon| (icon.uuid.unwrap(), icon.last_modified.get()));
    let all = groups.chain(entries).chain(icons);
    all.filter(|(_, changed)| changed.is_none())
        .map(|(uuid, _)| uuid)
        .collect()
}

/// One device has changed a lot, the other one still has the old state. The
/// merge must find out that nothing has to be taken from there.
///
/// Two things would be taken all the same, because nothing in the database
/// says that they are gone on purpose: versions that were removed from a
/// history, and deleted objects without a time.
#[test]
fn a_device_that_is_only_late_changes_nothing() {
    let mut steps = 0;
    for seed in seeds(400) {
        let _named = Seed(seed);
        let mut maker = Maker::new(seed, seed % 2 == 1);
        let mut old = maker.database(0);
        old.meta.history_max_items = (-1).into();
        old.meta.history_max_size = (-1).into();
        let undated = undated(&old);
        let mut new = old.clone();
        for number in 0..20 {
            let before = new.clone();
            // Behind all times that the document can have.
            let step = maker.step(&mut new, at(3000 + number));
            let removes_versions = matches!(step.kind, Kind::History(_) | Kind::Limits);
            let exists = |uuid: &Uuid| {
                let has_icon = new.meta.custom_icon(*uuid).is_some();
                new.group(*uuid).is_some() || new.entry(*uuid).is_some() || has_icon
            };
            let deletes_undated = !undated.iter().all(exists);
            if removes_versions || deletes_undated {
                new = before;
                continue;
            }
            steps += usize::from(step.result == Ok(true));
        }
        let merged = merged(&new, &old);
        assert_eq!(merged.log, Log::default(), "{seed}");
        assert_same(&merged.database, &new, &format!("seed {seed}"));
        assert!(merged.local.is_empty(), "{seed}: {:?}", merged.local);
    }
    assert!(steps > 4000, "{steps}");
}

/// The settings, the tree and the content, without what is no reason to write
/// a file: the state of the view, the uses, the order in the groups, histories
/// and custom data, a second copy of the same earlier version, lists and times without
/// anything in them, the place that an earlier version had, and the marks of the
/// standard fields. No program shows that place, and the settings of the database
/// say which standard fields are protected. A standard field without a text is the same
/// as none.
pub(crate) fn normal(database: &Database) -> Database {
    let mut database = without_view(database);
    let mut open = vec![&mut database.root];
    while let Some(group) = open.pop() {
        group.entries.sort_by_key(|entry| entry.uuid());
        group.groups.sort_by_key(|group| group.uuid);
        forget_uses(group.times.as_mut());
        for entry in &mut group.entries {
            forget_uses(entry.current.times.as_mut());
            forget_marks(&mut entry.current);
            forget_empty_fields(&mut entry.current);
            if entry.history == Some(History::default()) {
                entry.history = None;
            }
            let history = entry.history.iter_mut();
            let versions = history.map(|history| &mut history.versions);
            for version in versions.flat_map(|versions| {
                let time = |own: &EntryVersion| own.times.as_ref()?.last_modified.get();
                let key = |own: &EntryVersion| (time(own), checksum(own).unwrap());
                versions.sort_by_cached_key(key);
                versions.dedup_by_key(|own| key(own));
                versions
            }) {
                forget_uses(version.times.as_mut());
                forget_marks(version);
                forget_empty_fields(version);
                version.previous_parent = Value::Absent;
                if let Some(times) = &mut version.times {
                    times.location_changed = Value::Absent;
                }
                if version.times == Some(Times::default()) {
                    version.times = None;
                }
            }
        }
        open.extend(&mut group.groups);
    }
    if database.meta.custom_icons == Some(CustomIcons::default()) {
        database.meta.custom_icons = None;
    }
    if let Some(icons) = &mut database.meta.custom_icons {
        icons.icons.sort_by_key(|icon| icon.uuid);
    }
    if database.meta.custom_data == Some(CustomData::default()) {
        database.meta.custom_data = None;
    }
    if let Some(data) = &mut database.meta.custom_data {
        data.items.sort();
    }
    if database.deleted_objects == Some(DeletedObjects::default()) {
        database.deleted_objects = None;
    }
    if let Some(deleted) = &mut database.deleted_objects {
        deleted.objects.sort_by_key(|record| record.uuid);
    }
    database
}

fn forget_marks(version: &mut EntryVersion) {
    for field in &mut version.fields {
        let is_standard = field_name::STANDARD.contains(&field.name.expose());
        field.protected &= !is_standard;
    }
}

fn forget_empty_fields(version: &mut EntryVersion) {
    version.fields.retain(|field| {
        let is_standard = field_name::STANDARD.contains(&field.name.expose());
        !is_standard || !field.value.is_empty() || !field.unknown.is_empty()
    });
}

fn forget_uses(times: Option<&mut Times>) {
    if let Some(times) = times {
        times.last_accessed = Value::Absent;
        times.usage_count = Value::Absent;
    }
}

/// What a device and the target have after the device was in sync: it takes
/// what is new in the target, and writes the target if that lacks something.
/// Returns what was new for the device and for the target.
pub(crate) fn sync(device: &mut Database, target: &mut Database) -> [bool; 2] {
    let merged = merge(device, target).unwrap();
    assert_nothing_is_lost(&merged, [&*device, &*target]);
    let news = [&merged.local, &merged.remote].map(|changes| !changes.is_empty());
    *device = merged.database;
    if news[1] {
        *target = device.clone();
    }
    news
}

/// Nobody changes anything any more, and all devices are in sync one after the
/// other until nothing is new for anybody. `most` is the number of rounds that may
/// take. Returns the number of those in which somebody has written the target.
///
/// A device that takes something saves its own file, and that brings a new file to
/// every target. So it is not enough that nobody writes the target for itself.
pub(crate) fn come_to_rest(devices: &mut [Database], target: &mut Database, most: usize) -> usize {
    let mut rounds_with_writes = 0;
    for _ in 0..=most {
        // All of them, also behind the first one that has written.
        let news: Vec<_> = devices.iter_mut().map(|own| sync(own, target)).collect();
        if news.iter().flatten().all(|is_new| !is_new) {
            return rounds_with_writes;
        }
        rounds_with_writes += usize::from(news.iter().any(|[_, is_written]| *is_written));
    }
    panic!("the devices do not come to rest");
}

/// Three devices with wrong clocks change things and are in sync with one
/// target now and then, in any order. When nobody changes anything any more,
/// all get the same, and nobody writes.
///
/// Once around is usually enough for the target to have everything. It is not
/// if a device deletes an object, and the next one brings it back because it
/// has changed it later: a move or an earlier version that only the first
/// device had comes with this one the next time.
#[test]
fn three_devices_and_one_target() {
    const CLOCKS: [i64; 3] = [0, 150, -200];
    let mut late = 0;
    let seeds = seeds(300);
    for seed in seeds.clone() {
        let _named = Seed(seed);
        let mut maker = Maker::new(seed, seed % 2 == 1);
        let mut target = maker.database(0);
        let mut devices = [target.clone(), target.clone(), target.clone()];
        for round in 0..12 {
            let number = maker.below(3);
            let device = &mut devices[number];
            let clock = CLOCKS[number] + round * 40;
            let count = maker.below(6);
            change(&mut maker, device, count, clock);
            if maker.once_in(8) {
                save_elsewhere(&mut maker, device);
            }
            if maker.once_in(8) {
                drop_parts(device, lacks(&mut maker));
            }
            if maker.once_in(8) {
                drop_parts(&mut target, lacks(&mut maker));
            }
            if maker.once_in(2) {
                sync(device, &mut target);
            }
        }
        let rounds = come_to_rest(&mut devices, &mut target, 4);
        late += usize::from(rounds > 1);
        for (number, device) in devices.iter().enumerate() {
            let what = format!("seed {seed}, device {number}");
            let target = filled(&target, device);
            assert_same(&normal(device), &normal(&target), &what);
        }
    }
    assert!(late <= 1 + seeds.count() / 30, "{late}");
}
