//! What a database contains, as a list that knows nothing of the merge.

use std::collections::BTreeMap;

use keemesh_core::{
    edit::estimated_size,
    merge::Merged,
    model::{Database, Entry, EntryVersion, Group, Time, Unknown, Uuid, field_name},
};

/// The times of a deletion record, by the identifier of the object. Of several
/// records the newest one counts.
fn records(database: &Database) -> BTreeMap<Uuid, Time> {
    let mut records = BTreeMap::new();
    for record in database.deleted_objects.iter().flat_map(|all| &all.objects) {
        if let Some(time) = record.deleted.get() {
            let newest = records.entry(record.uuid).or_insert(time);
            *newest = time.max(*newest);
        }
    }
    records
}

/// Everything in a version that a user has entered, as a text. What counts as
/// the same when it is empty or absent is left out if it is empty.
fn content(version: &EntryVersion) -> String {
    let mut parts = known_content(version);
    parts.push(format!("unknown = {}", number_of_unknown(&version.unknown)));
    parts.sort();
    parts.join("\n")
}

fn known_content(version: &EntryVersion) -> Vec<String> {
    let mut parts = Vec::new();
    let mut note = |name: &str, value: String| {
        if !value.is_empty() {
            parts.push(format!("{name} = {value}"));
        }
    };
    let is_standard =
        |name: &str| ["Title", "UserName", "Password", "URL", "Notes"].contains(&name);
    for field in &version.fields {
        let (name, value) = (field.name.expose(), field.value.expose());
        let mark = if is_standard(name) { "" } else { "own " };
        note(&format!("{mark}field {name}"), format!("{mark}{value}"));
    }
    for file in &version.attachments {
        note(
            &format!("file {}", file.name.expose()),
            format!("{:?}", file.content.data().expose()),
        );
    }
    let texts = [
        ("link", version.override_url.as_ref()),
        (
            "sequence",
            version
                .auto_type
                .as_ref()
                .and_then(|own| own.default_sequence.as_ref()),
        ),
    ];
    for (name, text) in texts {
        note(name, text.map_or("", |text| text.expose()).to_owned());
    }
    for association in version.auto_type.iter().flat_map(|own| &own.associations) {
        let text = |text: Option<&keemesh_core::secret::SharedText>| {
            text.map_or("", |text| text.expose()).to_owned()
        };
        let window = text(association.window.as_ref());
        note(
            "window",
            window + " / " + &text(association.sequence.as_ref()),
        );
    }
    let mut tags = version.tags().unwrap();
    tags.sort_unstable();
    note("tags", tags.join(";"));
    for item in version.custom_data.iter().flat_map(|data| &data.items) {
        let texts = [&item.key, &item.value].map(|text| text.as_ref().map(|text| text.expose()));
        note("item", format!("{texts:?}"));
    }
    parts.sort();
    parts
}

/// The model does not show what is unknown, only how many elements there are.
/// The attributes do not count: those of a reference go with it if its icon is
/// deleted.
fn number_of_unknown(unknown: &Unknown) -> usize {
    numbers_of_unknown(unknown).0
}

/// The numbers of the unknown elements and attributes. The model does not show
/// more of them.
pub(crate) fn numbers_of_unknown(unknown: &Unknown) -> (usize, usize) {
    let shown = format!("{unknown:?}");
    let number = |part: &str| {
        let digits: String = part.chars().filter(char::is_ascii_digit).collect();
        digits.parse().unwrap()
    };
    let (elements, attributes) = shown.split_once(',').unwrap();
    (number(elements), number(attributes))
}

fn changed(version: &EntryVersion) -> Option<Time> {
    version.times.as_ref()?.last_modified.get()
}

fn group_changed(group: &Group) -> Option<Time> {
    group.times.as_ref()?.last_modified.get()
}

/// When an object was changed or moved the last time.
fn touched(times: Option<&keemesh_core::model::Times>) -> Option<Time> {
    let times = times?;
    times.last_modified.get().max(times.location_changed.get())
}

/// For everything in the groups of `side` that `other` has deleted, but that
/// were changed or moved after that: the time of this change. Nothing in such a
/// group goes with a record that is not newer, unless it is in another group
/// that `other` still has.
fn rescued(side: &Database, other: &Database) -> BTreeMap<Uuid, Time> {
    fn look(
        group: &Group,
        around: Option<Time>,
        is_there: &impl Fn(&Group) -> bool,
        is_rescued: &impl Fn(&Group) -> bool,
        found: &mut BTreeMap<Uuid, Time>,
    ) {
        let own = touched(group.times.as_ref()).filter(|_| is_rescued(group));
        let since = around.max(own).filter(|_| !is_there(group));
        let entries = group.entries.iter().map(Entry::uuid);
        let groups = group.groups.iter().map(|group| group.uuid);
        found.extend(
            entries
                .chain(groups)
                .filter_map(|uuid| Some((uuid, since?))),
        );
        for group in &group.groups {
            look(group, since, is_there, is_rescued, found);
        }
    }
    let deleted = records(other);
    let is_there = |group: &Group| other.group(group.uuid).is_some();
    let is_rescued = |group: &Group| {
        let time = deleted.get(&group.uuid);
        time.is_some_and(|time| touched(group.times.as_ref()) >= Some(*time))
    };
    let mut found = BTreeMap::new();
    look(&side.root, None, &is_there, &is_rescued, &mut found);
    found
}

fn is_there(entry: &Entry, version: &EntryVersion) -> bool {
    let wanted = (changed(version), content(version));
    // A file can lack what its program does not know.
    let is_form = |own: &EntryVersion| {
        content(own) == wanted.1
            || known_content(own) == known_content(version)
                && number_of_unknown(&own.unknown) > number_of_unknown(&version.unknown)
    };
    entry
        .versions()
        .any(|own| changed(own) == wanted.0 && is_form(own))
        // The current version can count as changed a second after a deletion.
        || changed(&entry.current) >= wanted.0 && is_form(&entry.current)
}

/// The size of a version for the limit of a history. A program can write empty
/// standard fields or leave them out, so all of them count.
fn size(version: &EntryVersion) -> u64 {
    let missing = field_name::STANDARD.into_iter();
    let missing = missing.filter(|name| version.field(name).is_none());
    let size = |name: &str| 40 + 2 * u64::try_from(name.len()).unwrap();
    estimated_size(version) + missing.map(size).sum::<u64>()
}

/// Whether the limits of the database have no room for one more version of
/// this size.
fn is_full(database: &Database, entry: &Entry, version: &EntryVersion) -> bool {
    let earlier = entry.earlier_versions();
    let items = u64::try_from(earlier.len()).unwrap();
    let taken: u64 = earlier.iter().map(size).sum();
    let meta = &database.meta;
    meta.history_max_items().is_some_and(|most| items >= most)
        || meta
            .history_max_size()
            .is_some_and(|most| taken + size(version) > most)
}

fn keeps_no_history(database: &Database) -> bool {
    let meta = &database.meta;
    [meta.history_max_items(), meta.history_max_size()].contains(&Some(0))
}

/// Checks that everything of both sides is in the merged database, or that a
/// deletion or a limit of the history says why it is not.
pub(crate) fn assert_nothing_is_lost(merged: &Merged, sides: [&Database; 2]) {
    let database = &merged.database;
    let kept = records(database);
    for (side, other) in [(sides[0], sides[1]), (sides[1], sides[0])] {
        let deleted = records(other);
        let rescued = rescued(side, other);
        let assert_deleted = |uuid: Uuid, touched: Option<Time>, what: &str| {
            let time = deleted.get(&uuid);
            let touched = touched.max(rescued.get(&uuid).copied());
            assert!(
                time.is_some_and(|time| Some(*time) > touched),
                "{what} {uuid:?} is lost"
            );
            assert_eq!(kept.get(&uuid), time, "{what} {uuid:?} has no record");
        };
        for entry in side.entries() {
            let uuid = entry.uuid();
            let Some(own) = database.entry(uuid) else {
                assert!(other.entry(uuid).is_none(), "both have {uuid:?}");
                assert_deleted(uuid, touched(entry.current.times.as_ref()), "entry");
                continue;
            };
            for version in entry.earlier_versions() {
                let is_explained = is_there(own, version) || is_full(database, own, version);
                assert!(is_explained, "a version of {uuid:?} is lost");
            }
            let is_kept = is_there(own, &entry.current);
            assert!(
                is_kept || keeps_no_history(database),
                "the current version of {uuid:?} is lost"
            );
        }
        for group in side.groups() {
            let uuid = group.uuid;
            let Some(own) = database.group(uuid) else {
                assert!(other.group(uuid).is_none(), "both have {uuid:?}");
                assert_deleted(uuid, touched(group.times.as_ref()), "group");
                continue;
            };
            let texts = |group: &Group| {
                [&group.name, &group.notes]
                    .map(|text| text.as_ref().map(|text| text.expose().to_owned()))
            };
            // The newer properties count.
            if other
                .group(uuid)
                .is_none_or(|other| group_changed(other) < group_changed(group))
            {
                assert_eq!(texts(own), texts(group), "group {uuid:?}");
            }
        }
        let icons = |database: &Database| -> BTreeMap<Uuid, usize> {
            let icons = database.meta.custom_icons.iter().flat_map(|all| &all.icons);
            let size = |data: &std::sync::Arc<keemesh_core::secret::SecretBytes>| data.len();
            icons
                .filter_map(|icon| Some((icon.uuid?, icon.data.known().map_or(0, size))))
                .collect()
        };
        let own = icons(database);
        for uuid in icons(side).keys().filter(|uuid| !own.contains_key(uuid)) {
            assert!(deleted.contains_key(uuid), "icon {uuid:?} is lost");
            assert!(kept.contains_key(uuid), "icon {uuid:?} has no record");
        }
        // Nothing refers to an icon that is gone because of the merge.
        let mut references = database.groups().map(Group::custom_icon).chain(
            database
                .entries()
                .flat_map(Entry::versions)
                .map(EntryVersion::custom_icon),
        );
        let had = icons(side);
        assert!(!references.any(|icon| {
            icon.is_some_and(|icon| had.contains_key(&icon) && !own.contains_key(&icon))
        }));
        let items = |database: &Database| -> Vec<String> {
            let items = database
                .meta
                .custom_data
                .iter()
                .flat_map(|data| &data.items);
            items
                .filter_map(|item| Some(item.key.as_ref()?.expose().to_owned()))
                .collect()
        };
        let own = items(database);
        assert!(
            items(side).iter().all(|name| own.contains(name)),
            "custom data is lost"
        );
        // Every record stays, or its object is there.
        for uuid in records(side).keys() {
            let exists = database.entry(*uuid).is_some()
                || database.group(*uuid).is_some()
                || icons(database).contains_key(uuid);
            assert!(exists || kept.contains_key(uuid), "record of {uuid:?}");
        }
    }
}
