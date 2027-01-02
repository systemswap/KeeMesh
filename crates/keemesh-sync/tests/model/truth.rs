//! What a family has done, in the order in which it has happened, and what must be so
//! in the end.
//!
//! With clocks that are right, the last one who did something has his will: the last
//! content of an entry is the current one, and the last move says where it is. Nothing
//! here asks the merge or the times in the database.

use std::collections::{BTreeMap, BTreeSet};

use keemesh_core::model::{Database, EntryVersion, Time, Uuid};

/// What a version of an entry says, without the custom icon, which goes with the icon.
pub(crate) fn said(version: &EntryVersion) -> String {
    let mut parts = Vec::new();
    for field in &version.fields {
        if !field.value.is_empty() {
            parts.push(format!("{}={}", field.name.expose(), field.value.expose()));
        }
    }
    for file in &version.attachments {
        let content = String::from_utf8_lossy(file.content.data().expose()).into_owned();
        parts.push(format!("[{}]={content}", file.name.expose()));
    }
    let mut tags = version.tags().unwrap();
    tags.sort_unstable();
    if !tags.is_empty() {
        parts.push(format!("tags={tags:?}"));
    }
    parts.sort();
    parts.join(", ")
}

/// What has happened with one object.
#[derive(Debug, Clone, Default)]
pub(crate) struct Object {
    pub(crate) is_group: bool,
    /// Every content that was ever saved, in the order of the real time.
    contents: Vec<(i64, String)>,
    icon: Option<(i64, Option<Uuid>)>,
    parent: Option<(i64, Uuid)>,
    deleted: Option<i64>,
}

impl Object {
    fn touched(&self) -> i64 {
        let content = self.contents.last().map_or(0, |(time, _)| *time);
        content.max(self.parent.map_or(0, |(time, _)| time))
    }

    /// Whether a user has deleted it, and nobody has touched it later.
    fn is_gone(&self) -> bool {
        self.deleted.is_some_and(|deleted| deleted > self.touched())
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Truth {
    pub(crate) objects: BTreeMap<Uuid, Object>,
    /// The image of each icon and when it was deleted.
    icons: BTreeMap<Uuid, (i64, String, Option<i64>)>,
    settings: BTreeMap<&'static str, (i64, String)>,
    /// Whether histories were ever limited.
    pub(crate) has_limits: bool,
}

/// An entry or a group.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Thing {
    parent: Uuid,
    says: String,
    icon: Option<Uuid>,
    /// The earlier versions of an entry with their times.
    earlier: BTreeSet<(Option<i64>, String)>,
}

/// Everything in a database that is compared, in a form of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct State {
    entries: BTreeMap<Uuid, Thing>,
    groups: BTreeMap<Uuid, Thing>,
    icons: BTreeMap<Uuid, String>,
    settings: BTreeMap<&'static str, String>,
    deleted: BTreeSet<Uuid>,
}

fn settings_of(database: &Database) -> BTreeMap<&'static str, String> {
    let meta = &database.meta;
    let text = |text: &Option<keemesh_core::secret::SharedText>| {
        text.as_ref()
            .map_or(String::new(), |it| it.expose().to_owned())
    };
    BTreeMap::from([
        ("name", text(&meta.name)),
        ("description", text(&meta.description)),
        ("user name", text(&meta.default_user_name)),
        ("templates", format!("{:?}", meta.entry_templates_group())),
        (
            "bin",
            format!("{} {:?}", meta.is_recycle_bin_enabled(), meta.recycle_bin()),
        ),
        (
            "limits",
            format!(
                "{:?} {:?}",
                meta.history_max_items(),
                meta.history_max_size()
            ),
        ),
    ])
}

fn icons_of(database: &Database) -> BTreeMap<Uuid, String> {
    let icons = database.meta.custom_icons.iter().flat_map(|all| &all.icons);
    icons
        .map(|icon| {
            let image = icon.data.known().unwrap();
            let image = String::from_utf8_lossy(image.expose()).into_owned();
            (icon.uuid.unwrap(), image)
        })
        .collect()
}

impl State {
    pub(crate) fn of(database: &Database) -> Self {
        let mut entries = BTreeMap::new();
        let mut groups = BTreeMap::new();
        for group in database.groups() {
            for entry in &group.entries {
                let time = |version: &EntryVersion| {
                    let changed = version.times.as_ref().unwrap().last_modified.get();
                    changed.and_then(Time::to_unix)
                };
                let earlier = entry.earlier_versions().iter();
                let earlier = earlier.map(|version| (time(version), said(version)));
                let own = Thing {
                    parent: group.uuid,
                    says: said(&entry.current),
                    icon: entry.current.custom_icon(),
                    earlier: earlier.collect(),
                };
                entries.insert(entry.uuid(), own);
            }
            for inner in &group.groups {
                let notes = inner.notes.as_ref().map_or("", |notes| notes.expose());
                let own = Thing {
                    parent: group.uuid,
                    says: format!("{} / {notes}", inner.name()),
                    icon: inner.custom_icon(),
                    earlier: BTreeSet::new(),
                };
                groups.insert(inner.uuid, own);
            }
        }
        let records = database.deleted_objects.iter().flat_map(|all| &all.objects);
        Self {
            entries,
            groups,
            icons: icons_of(database),
            settings: settings_of(database),
            deleted: records.map(|record| record.uuid).collect(),
        }
    }

    fn parent(&self, object: Uuid) -> Option<Uuid> {
        let things = [&self.entries, &self.groups];
        let mut things = things.iter().filter_map(|all| all.get(&object));
        things.next().map(|own| own.parent)
    }

    /// What is not the same, in words.
    pub(crate) fn differences(&self, other: &Self) -> Vec<String> {
        let mut found = Vec::new();
        fn compare<K: Ord + std::fmt::Debug, V: PartialEq + std::fmt::Debug>(
            what: &str,
            one: &BTreeMap<K, V>,
            other: &BTreeMap<K, V>,
            found: &mut Vec<String>,
        ) {
            let keys: BTreeSet<_> = one.keys().chain(other.keys()).collect();
            for key in keys {
                if one.get(key) != other.get(key) {
                    let (one, other) = (one.get(key), other.get(key));
                    found.push(format!("{what} {key:?}:\n   {one:?}\n   {other:?}"));
                }
            }
        }
        compare("entry", &self.entries, &other.entries, &mut found);
        compare("group", &self.groups, &other.groups, &mut found);
        compare("icon", &self.icons, &other.icons, &mut found);
        compare("setting", &self.settings, &other.settings, &mut found);
        if self.deleted != other.deleted {
            found.push("other deleted objects".to_owned());
        }
        found
    }

    /// The same for two copies that nobody writes any more. Their limits for the
    /// histories can differ: a merge never lowers the own one (SYNC-20, KDBX-11), and that
    /// alone is no reason to write the target (SYNC-22).
    pub(crate) fn disagreements(&self, other: &Self) -> Vec<String> {
        let [own, other] = [self, other].map(|state| {
            let mut state = state.clone();
            state.settings.remove("limits");
            state
        });
        own.differences(&other)
    }
}

impl Truth {
    /// Takes what is different between two states of the database of one user as what this
    /// user has done at this time. `changed` is the entry whose content was changed.
    pub(crate) fn note(
        &mut self,
        before: &Database,
        after: &Database,
        changed: Option<Uuid>,
        now: i64,
    ) {
        let (old, new) = (State::of(before), State::of(after));
        for (uuid, own) in &new.entries {
            let was = old.entries.get(uuid);
            let has_content = was.is_none() || changed == Some(*uuid);
            self.note_thing(*uuid, was, own, has_content, now);
        }
        for (uuid, own) in &new.groups {
            let was = old.groups.get(uuid);
            let has_content = was.is_none_or(|was| was.says != own.says);
            self.note_thing(*uuid, was, own, has_content, now);
            self.objects.get_mut(uuid).unwrap().is_group = true;
        }
        for (uuid, image) in &new.icons {
            if old.icons.get(uuid) != Some(image) {
                let deleted = self.icons.get(uuid).and_then(|icon| icon.2);
                self.icons.insert(*uuid, (now, image.clone(), deleted));
            }
        }
        for uuid in new.deleted.difference(&old.deleted) {
            if let Some(object) = self.objects.get_mut(uuid) {
                object.deleted = Some(now);
            }
            if let Some(icon) = self.icons.get_mut(uuid) {
                icon.2 = Some(now);
            }
        }
        for (name, value) in new.settings {
            if old.settings.get(name) != Some(&value) {
                self.settings.insert(name, (now, value));
            }
        }
    }

    fn note_thing(
        &mut self,
        uuid: Uuid,
        was: Option<&Thing>,
        own: &Thing,
        has_content: bool,
        now: i64,
    ) {
        let object = self.objects.entry(uuid).or_default();
        if has_content {
            object.contents.push((now, own.says.clone()));
            object.icon = Some((now, own.icon));
        }
        if was.is_none_or(|was| was.parent != own.parent) {
            object.parent = Some((now, own.parent));
        }
    }

    /// What is not as it must be. With `is_in_order` the clocks were right.
    pub(crate) fn check(&self, state: &State, is_in_order: bool) -> Vec<String> {
        let mut found = Vec::new();
        for (uuid, object) in &self.objects {
            let exists = state.parent(*uuid).is_some();
            let was_deleted = object.deleted.is_some();
            if !exists {
                if !was_deleted || is_in_order && !object.is_gone() {
                    let what = if object.is_group { "group" } else { "entry" };
                    found.push(format!("{what} {uuid:?} is lost: {object:?}"));
                }
                continue;
            }
            if !object.is_group {
                self.check_entry(*uuid, object, state, is_in_order, &mut found);
            } else if is_in_order && !was_deleted {
                let (_, wanted) = object.contents.last().unwrap();
                let own = &state.groups[uuid].says;
                if own != wanted {
                    found.push(format!("group {uuid:?} is {own:?}, not {wanted:?}"));
                }
            }
            // What was done before somebody deleted it counts as deleted as well.
            let counts = |time: i64| object.deleted.is_none_or(|deleted| deleted < time);
            if let Some((time, parent)) = object.parent
                && is_in_order
                && counts(time)
                && !object.is_group
                && state.groups.contains_key(&parent)
                && !self.was_deleted(parent)
                && state.parent(*uuid) != Some(parent)
            {
                let own = state.parent(*uuid);
                found.push(format!("{uuid:?} is in {own:?}, not in {parent:?}"));
            }
        }
        for (uuid, (time, image, deleted)) in &self.icons {
            let counts = deleted.is_none_or(|deleted| deleted < *time);
            match state.icons.get(uuid) {
                None if deleted.is_none() => found.push(format!("icon {uuid:?} is lost")),
                Some(own) if own != image && is_in_order && counts => {
                    found.push(format!("icon {uuid:?} has an older image"));
                }
                _ => {}
            }
        }
        for (name, (_, wanted)) in &self.settings {
            let own = &state.settings[name];
            // A group that is gone is no recycle bin any more.
            let mut gone = self.objects.iter().filter(|(_, own)| own.deleted.is_some());
            if gone.any(|(uuid, _)| wanted.contains(&format!("{uuid:?}"))) {
                continue;
            }
            if is_in_order && own != wanted {
                found.push(format!("the setting {name} is {own:?}, not {wanted:?}"));
            }
        }
        found
    }

    fn was_deleted(&self, uuid: Uuid) -> bool {
        self.objects
            .get(&uuid)
            .is_some_and(|own| own.deleted.is_some())
    }

    fn check_entry(
        &self,
        uuid: Uuid,
        object: &Object,
        state: &State,
        is_in_order: bool,
        found: &mut Vec<String>,
    ) {
        let own = &state.entries[&uuid];
        let (current, icon) = (&own.says, &own.icon);
        let (time, wanted) = object.contents.last().unwrap();
        let counts = object.deleted.is_none_or(|deleted| deleted < *time);
        if is_in_order && counts && current != wanted {
            found.push(format!("entry {uuid:?} is {current:?}, not {wanted:?}"));
        }
        if let Some((time, wanted)) = object.icon
            && is_in_order
            && counts
            && object.contents.last().unwrap().0 == time
            && *icon != wanted
            && wanted
                .is_some_and(|wanted| self.icons.get(&wanted).is_some_and(|own| own.2.is_none()))
        {
            found.push(format!("entry {uuid:?} has icon {icon:?}, not {wanted:?}"));
        }
        if self.has_limits || object.deleted.is_some() {
            return;
        }
        for (_, content) in &object.contents {
            let is_there = content == current || own.earlier.iter().any(|own| own.1 == *content);
            if !is_there {
                found.push(format!("entry {uuid:?} has lost {content:?}"));
            }
        }
    }
}
