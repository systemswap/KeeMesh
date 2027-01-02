//! Whether everything that a device had is still there, value by value: every
//! version of an entry, and of all that has no history the newest value.

use keemesh_core::{
    edit::{ProtectedFields, estimated_size},
    merge::{Checksum, checksum},
    model::{
        CustomDataItem, Database, Entry, EntryVersion, Group, Meta, Time, Times, Unknown, Uuid,
        Value,
    },
};

use super::opened::shorten;

/// The versions of the same second of which the original keeps only one. They
/// are missing, and not because of this program.
pub(super) type InSameSecond = usize;

/// Finds what is not in a database, although one of the others had it and
/// nothing in the database says why: no record of a deletion, no newer value and
/// no limit of the history.
pub(super) fn missing(had: &[&Database], now: &Database) -> (Vec<String>, InSameSecond) {
    let mut search = Search::new(had, now);
    search.entries();
    search.groups();
    search.places();
    search.settings();
    search.data();
    search.icons();
    (search.missing, search.in_same_second)
}

/// Finds what a target lacks of a database although it can hold it. Whoever has
/// written the target does not know what `drop` takes away, has limits of its own
/// for the histories and has only one version of a second in them (SYNC-22).
pub(super) fn missing_at_target(
    own: &Database,
    target: &Database,
    drop: impl Fn(&mut Database),
) -> Vec<String> {
    let (mut own, mut target) = (own.clone(), target.clone());
    drop(&mut own);
    drop(&mut target);
    shorten(&mut own);
    // The program there adds the versions to its own ones and shortens the history again.
    for uuid in target.entries().map(Entry::uuid).collect::<Vec<_>>() {
        let Some(entry) = own.entry_mut(uuid) else {
            continue;
        };
        let known = target.entry(uuid).unwrap().earlier_versions();
        let time = |version: &EntryVersion| modified(version.times.as_ref());
        let Some(history) = &mut entry.history else {
            continue;
        };
        let has = |own: &EntryVersion| known.iter().any(|known| time(known) == time(own));
        history.versions.retain(|own| !has(own));
        history.versions.extend_from_slice(known);
    }
    let (limits, known) = (&mut own.meta, &target.meta);
    limits
        .history_max_items
        .clone_from(&known.history_max_items);
    limits.history_max_size.clone_from(&known.history_max_size);
    shorten(&mut own);
    missing(&[&own], &target).0
}

struct Search<'d> {
    had: &'d [&'d Database],
    now: &'d Database,
    missing: Vec<String>,
    in_same_second: InSameSecond,
}

fn modified(times: Option<&Times>) -> Option<Time> {
    times?.last_modified.get()
}

fn moved(times: Option<&Times>) -> Option<Time> {
    times?.location_changed.get()
}

/// What a version contains. The reference to an icon does not count: it goes
/// with the icon.
fn content(version: &EntryVersion) -> Checksum {
    let version = EntryVersion {
        custom_icon: Value::Absent,
        ..version.clone()
    };
    checksum(&version).unwrap()
}

/// The size that counts for the limit, with the empty standard fields that a
/// program can leave out.
fn size(version: &EntryVersion) -> u64 {
    let mut version = version.clone();
    for name in ["Title", "UserName", "Password", "URL", "Notes"] {
        if version.field(name).is_none() {
            version.set_field(name, "".into(), false);
        }
    }
    estimated_size(&version)
}

/// Whether a version has everything that another one contains. It can have more:
/// what other programs do not know or what a file of KDBX 4.0 cannot hold is
/// missing in one of them.
fn has_all(own: &EntryVersion, wanted: &EntryVersion) -> bool {
    let mut own = own.clone();
    if wanted.is_quality_checked() {
        own.quality_check = Value::Absent;
    }
    if wanted.unknown.is_empty() {
        own.unknown = Unknown::default();
    }
    content(&own) == content(wanted)
}

/// The tags of a group. A program can leave them out if there are none.
fn tags(group: &Group) -> &str {
    group.tags.as_ref().map_or("", |tags| tags.expose())
}

/// What a group contains without what a program may drop.
fn bare(group: &Group) -> Group {
    Group {
        tags: None,
        unknown: Unknown::default(),
        ..properties(group)
    }
}

/// What a group contains, without what has a time of its own or belongs to the
/// view.
fn properties(group: &Group) -> Group {
    let expiry = group.times.as_ref().map(|times| Times {
        expires: times.expires.clone(),
        expiry: times.expiry.clone(),
        ..Times::default()
    });
    Group {
        times: expiry,
        custom_icon: Value::Absent,
        expanded: Value::Absent,
        last_top_visible_entry: Value::Absent,
        previous_parent: Value::Absent,
        entries: Vec::new(),
        groups: Vec::new(),
        ..group.clone()
    }
}

/// Of several values with a time those with the newest one.
fn newest<K: Ord + Copy, V>(values: impl Iterator<Item = (K, V)>) -> Vec<V> {
    let values: Vec<(K, V)> = values.collect();
    let newest = values.iter().map(|(time, _)| *time).max();
    let values = values.into_iter();
    let values = values.filter(|(time, _)| Some(*time) == newest);
    values.map(|(_, value)| value).collect()
}

/// The group in which an object is, and when it was moved there.
fn place(database: &Database, uuid: Uuid) -> Option<(Option<Time>, Uuid)> {
    database.groups().find_map(|group| {
        let mut entries = group.entries.iter().map(|own| &own.current);
        let mut groups = group.groups.iter();
        let times = match entries.find(|own| own.uuid == uuid) {
            Some(entry) => entry.times.as_ref(),
            None => groups.find(|own| own.uuid == uuid)?.times.as_ref(),
        };
        Some((moved(times), group.uuid))
    })
}

impl<'d> Search<'d> {
    fn new(had: &'d [&'d Database], now: &'d Database) -> Self {
        Self {
            had,
            now,
            missing: Vec::new(),
            in_same_second: 0,
        }
    }

    fn is_deleted(&self, uuid: Uuid, since: Option<Time>) -> bool {
        let mut records = self.now.deleted_objects.iter().flat_map(|all| &all.objects);
        records.any(|record| record.uuid == uuid && record.deleted.get() >= since)
    }

    /// Whether one of the devices had deleted an object.
    fn was_deleted(&self, uuid: Uuid, since: Option<Time>) -> bool {
        let had = self.had.iter().flat_map(|had| &had.deleted_objects);
        let mut records = had.flat_map(|all| &all.objects);
        records.any(|record| record.uuid == uuid && record.deleted.get() >= since)
    }

    /// Whether the limits of the database, or those that a device has had, leave no
    /// room for a version behind the newer ones. One that is later than the current
    /// version comes from a clock that ran ahead and goes first (KDBX-11).
    fn is_full(&self, entry: &Entry, version: &EntryVersion) -> bool {
        let time = |version: &EntryVersion| modified(version.times.as_ref());
        let known = self.had.iter().filter_map(|had| had.entry(entry.uuid()));
        let mut known = known.chain([entry]);
        let is_ahead = known.any(|own| time(version) > time(&own.current));
        let versions = entry.earlier_versions().iter();
        let newer = versions.filter(|own| is_ahead || time(own) >= time(version));
        let newer: Vec<u64> = newer.map(size).collect();
        let count = u64::try_from(newer.len()).unwrap();
        let size = newer.iter().sum::<u64>() + size(version);
        let limits = self.had.iter().chain([&self.now]).map(|own| &own.meta);
        limits.into_iter().any(|meta| {
            let items = meta.history_max_items();
            let most = meta.history_max_size();
            items.is_some_and(|items| count >= items) || most.is_some_and(|most| size > most)
        })
    }

    fn entries(&mut self) {
        for entry in self.had.iter().flat_map(|had| had.entries()) {
            let uuid = entry.uuid();
            let time = |version: &EntryVersion| modified(version.times.as_ref());
            let Some(found) = self.now.entry(uuid) else {
                if !self.is_deleted(uuid, time(&entry.current)) {
                    self.missing.push(format!("entry {uuid:?}"));
                }
                continue;
            };
            // Whoever has got the record of a later deletion first has dropped the
            // entry with its history. The current one comes from a device that has
            // changed it after that.
            if self.was_deleted(uuid, time(&entry.current)) {
                continue;
            }
            for version in entry.versions() {
                let wanted = content(version);
                // A version is not kept a second time if a later one has the same
                // content.
                let mut later = found.versions().filter(|own| time(own) >= time(version));
                let is_there = later.any(|own| has_all(own, version));
                // The later one with the same content can also be the one of its second
                // that the original has dropped.
                let had = self.had.iter().filter_map(|had| had.entry(uuid));
                let mut had = had.flat_map(Entry::versions);
                let is_in_same_second = had.any(|own| {
                    content(own) == wanted
                        && time(own) >= time(version)
                        && found.versions().any(|found| time(found) == time(own))
                });
                if is_there || self.is_full(found, version) {
                    continue;
                }
                if is_in_same_second {
                    self.in_same_second += 1;
                } else {
                    let what = format!("version {:?} of entry {uuid:?}", time(version));
                    self.missing.push(what);
                }
            }
        }
    }

    fn groups(&mut self) {
        let mut all: Vec<Uuid> = self
            .had
            .iter()
            .flat_map(|had| had.groups())
            .map(|own| own.uuid)
            .collect();
        all.sort_unstable();
        all.dedup();
        for uuid in all {
            let known = self.had.iter().filter_map(|had| had.group(uuid));
            let time = |group: &Group| modified(group.times.as_ref());
            let known = newest(known.map(|own| (time(own), own)));
            // Whoever has got the record of a later deletion first has dropped it.
            let was_deleted = self.was_deleted(uuid, time(known[0]));
            let is_kept = match self.now.group(uuid) {
                // Of several with the same time one counts. What a program may drop
                // comes from any of them that has it.
                Some(found) => {
                    let mut same = known.iter().filter(|own| bare(own) == bare(found));
                    let had = self.had.iter().filter_map(|had| had.group(uuid));
                    let has_tags = match tags(found) {
                        "" => same.clone().all(|own| tags(own).is_empty()),
                        found => had.clone().any(|own| tags(own) == found),
                    };
                    let has_unknown =
                        !found.unknown.is_empty() || same.clone().all(|own| own.unknown.is_empty());
                    was_deleted || same.next().is_some() && has_tags && has_unknown
                }
                None => self.is_deleted(uuid, time(known[0])),
            };
            if !is_kept {
                self.missing.push(format!("group {uuid:?}"));
            }
        }
    }

    /// The newest move counts. It is only not possible if it leads into a group
    /// that is gone, and the original forgets it if the object was deleted before.
    /// It also leaves out the move of a group into one that is still in it. If two
    /// moves exclude each other, a group can come into the topmost one, but nobody
    /// may make up another place.
    fn places(&mut self) {
        let mut all: Vec<Uuid> = self.now.groups().map(|own| own.uuid).collect();
        all.extend(self.now.entries().map(Entry::uuid));
        for uuid in all {
            let Some((_, found)) = place(self.now, uuid) else {
                continue;
            };
            let known = self.had.iter().filter_map(|had| place(had, uuid));
            let known = match self.now.group(uuid) {
                Some(_) => known
                    .map(|(_, group)| group)
                    .chain([self.now.root.uuid])
                    .collect(),
                None => newest(known),
            };
            let is_explained = known.is_empty()
                || known.contains(&found)
                || self.was_deleted(uuid, None)
                || !known.iter().any(|group| self.now.group(*group).is_some());
            if !is_explained {
                self.missing.push(format!("place of {uuid:?}"));
            }
        }
    }

    fn setting<V: PartialEq>(
        &mut self,
        name: &str,
        time: impl Fn(&Meta) -> &Value<Time>,
        value: impl Fn(&Meta) -> V,
    ) {
        let had = self.had.iter().map(|had| &had.meta);
        let known = newest(had.map(|had| (time(had).get(), value(had))));
        if !known.contains(&value(&self.now.meta)) {
            self.missing.push(format!("setting {name}"));
        }
    }

    fn settings(&mut self) {
        self.setting("name", |meta| &meta.name_changed, |meta| meta.name.clone());
        self.setting(
            "description",
            |meta| &meta.description_changed,
            |meta| meta.description.clone(),
        );
        self.setting(
            "user name",
            |meta| &meta.default_user_name_changed,
            |meta| meta.default_user_name.clone(),
        );
        // The group can be gone, or it was for a while.
        let is_there = |bin: &Value<Uuid>| {
            let bin = bin.get();
            bin.is_some_and(|own| self.now.group(own).is_some() && !self.was_deleted(own, None))
        };
        let had = self.had.iter().map(|had| &had.meta);
        let bins = newest(had.map(|had| (had.recycle_bin_changed.get(), &had.recycle_bin)));
        if bins.into_iter().all(is_there) {
            self.setting(
                "recycle bin",
                |meta| &meta.recycle_bin_changed,
                |meta| meta.recycle_bin.clone(),
            );
        }
        // The original does not merge these. Nobody may make up another value.
        let general = |meta: &Meta| {
            [
                format!("{:?}", meta.maintenance_history_days),
                format!("{:?}", ProtectedFields::of(meta)),
                format!("{:?}", meta.colour),
                format!("{:?}", meta.history_max_items),
                format!("{:?}", meta.history_max_size),
            ]
        };
        let known: Vec<_> = self.had.iter().map(|had| general(&had.meta)).collect();
        for (place, value) in general(&self.now.meta).into_iter().enumerate() {
            if !known.iter().any(|own| own[place] == value) {
                self.missing.push(format!("general setting {place}"));
            }
        }
    }

    /// Of an item without a time only the settings say how new it is, and they
    /// change with other things too. So any known value will do.
    fn data(&mut self) {
        let items = |database: &Database| {
            let data = database.meta.custom_data.iter();
            let items = data.flat_map(|data| data.items.clone());
            items.collect::<Vec<_>>()
        };
        let had: Vec<_> = self.had.iter().flat_map(|had| items(had)).collect();
        let now = items(self.now);
        for item in &had {
            let known = had.iter().filter(|own| own.key == item.key);
            // An older program can have dropped a time. Then nobody knows it.
            let is_undated = known.clone().any(|own| own.last_modified.get().is_none());
            let time = |own: &CustomDataItem| own.last_modified.get().filter(|_| !is_undated);
            let known = newest(known.map(|own| (time(own), &own.value)));
            let found = now.iter().find(|own| own.key == item.key);
            if !found.is_some_and(|found| known.contains(&&found.value)) {
                self.missing.push(format!("data {:?}", item.key));
            }
        }
    }

    fn icons(&mut self) {
        let icons = |database: &Database| {
            let icons = database.meta.custom_icons.iter();
            let icons = icons.flat_map(|all| all.icons.clone());
            icons.collect::<Vec<_>>()
        };
        let had: Vec<_> = self.had.iter().flat_map(|had| icons(had)).collect();
        let now = icons(self.now);
        for icon in &had {
            let uuid = icon.uuid.unwrap();
            // If it is still used after its deletion, it counts as changed a second
            // later, and that can be when another device has really changed it.
            let time = icon.last_modified.get();
            let time = time.map(|time| Time::from_seconds(time.seconds() - 1));
            if self.was_deleted(uuid, time) {
                continue;
            }
            let known = had.iter().filter(|own| own.uuid == icon.uuid);
            let newest = newest(known.clone().map(|own| (own.last_modified.get(), own)));
            let is_kept = match now.iter().find(|own| own.uuid == icon.uuid) {
                // The name can be missing in a file of an older program. Then it
                // comes from any other one.
                Some(found) => {
                    let mut same = newest.iter().filter(|own| own.data == found.data);
                    // If nothing says which image is newer, that of the target counts
                    // as it is, and it can be the other one in between.
                    let mut others = newest.iter().filter(|own| own.data != found.data);
                    let has_name = match found.name {
                        None => {
                            same.clone().all(|own| own.name.is_none())
                                || others.any(|own| own.name.is_none())
                        }
                        Some(_) => known.clone().any(|own| own.name == found.name),
                    };
                    same.next().is_some() && has_name
                }
                None => self.is_deleted(uuid, None),
            };
            if !is_kept {
                self.missing.push(format!("icon {uuid:?}"));
            }
        }
    }
}
