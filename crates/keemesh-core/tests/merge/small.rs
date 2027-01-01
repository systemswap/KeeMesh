//! Small databases in states that no program would leave behind.
//!
//! There are few objects, few texts and few times, so the same ones meet all
//! the time: objects that are deleted and there, versions of the same second,
//! moves in a circle, times at the end of the calendar, icons that are missing,
//! repeated versions. The random changes of `properties` hardly ever lead there.

use std::sync::{Arc, LazyLock};

use keemesh_core::{
    kdbx::Attachment,
    model::{
        AttachedFile, CustomData, CustomDataItem, CustomIcon, CustomIcons, Database, DeletedObject,
        DeletedObjects, Entry, EntryVersion, Group, History, Time, Times, Unknown, Uuid, Value,
    },
    secret::SecretBytes,
};

use crate::{doc, example::uuid, maker::Maker};

/// The last second that the original can express, at the end of the year 9999.
const LAST_SECOND: i64 = 315_537_897_599;

const TOP: u8 = 1;
const GROUPS: [u8; 5] = [2, 3, 4, 5, 6];
const ENTRIES: [u8; 5] = [10, 11, 12, 13, 14];
const ICONS: [u8; 3] = [90, 91, 92];

/// What another program can have added to an object or to the settings.
static UNKNOWN: LazyLock<Vec<Unknown>> = LazyLock::new(|| {
    let contents = [
        "",
        "",
        "",
        "",
        "<New>1</New>",
        "<New>2</New>",
        "<New>1</New><Other a=\"1\"/>",
        "<New>1</New><New>2</New><New>2</New>",
        "<New>2</New>text",
        "<Other a=\"2\"><Deep/></Other>words",
    ];
    let read = |content: &str| {
        let (database, _) = doc::read(&doc::with_meta(content)).unwrap();
        database.meta.unknown
    };
    contents.map(read).to_vec()
});

/// How a small database is made.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Kind {
    /// Whether times can be missing, unreadable or at the end of the calendar.
    pub(crate) has_odd_times: bool,
    /// Whether there are records of the deletion of objects that are there.
    pub(crate) has_wrong_records: bool,
    /// Whether histories are shortened.
    pub(crate) has_limits: bool,
    /// Whether groups and entries refer to icons that are not there.
    pub(crate) has_missing_icons: bool,
}

impl Kind {
    /// Nothing of it in every second database, and otherwise all combinations in turn,
    /// except for one: an object without any time whose deletion the same side has a
    /// record of.
    pub(crate) fn of(seed: u64) -> Self {
        let number = if seed.is_multiple_of(2) { 0 } else { seed / 2 };
        let state = number % 3;
        Self {
            has_odd_times: state == 1,
            has_wrong_records: state == 2,
            has_limits: number / 3 % 2 == 1,
            has_missing_icons: number / 6 % 2 == 1,
        }
    }

    /// Whether any of this is the case.
    pub(crate) fn is_odd(self) -> bool {
        self.has_odd_times || self.has_wrong_records || self.has_limits || self.has_missing_icons
    }
}

pub(crate) struct Small {
    pub(crate) maker: Maker,
    kind: Kind,
}

impl Small {
    pub(crate) fn new(seed: u64, kind: Kind) -> Self {
        let maker = Maker::new(seed, true);
        Self { maker, kind }
    }

    fn time(&mut self) -> Value<Time> {
        if self.kind.has_odd_times && self.maker.once_in(8) {
            let odd = [
                Value::Absent,
                Value::Absent,
                Value::Unreadable("then".into()),
                Time::from_seconds(LAST_SECOND - 1).into(),
                Time::from_seconds(LAST_SECOND).into(),
                Time::from_seconds(LAST_SECOND).into(),
                Time::from_seconds(LAST_SECOND + 1).into(),
                Time::from_seconds(i64::MAX).into(),
                Time::from_seconds(i64::MIN).into(),
            ];
            return self.maker.one_of(&odd);
        }
        let seconds = i64::try_from(self.maker.below(9)).unwrap();
        crate::example::at(seconds).into()
    }

    fn times(&mut self) -> Option<Times> {
        if self.kind.has_odd_times && self.maker.once_in(20) {
            return None;
        }
        Some(Times {
            last_modified: self.time(),
            location_changed: self.time(),
            last_accessed: self.time(),
            usage_count: u64::try_from(self.maker.below(3)).unwrap().into(),
            ..Times::default()
        })
    }

    fn unknown(&mut self) -> Unknown {
        if self.maker.once_in(3) {
            self.maker.one_of(&UNKNOWN)
        } else {
            Unknown::default()
        }
    }

    fn icon(&mut self) -> Value<Uuid> {
        if self.maker.once_in(2) {
            return Value::Absent;
        }
        uuid(self.maker.one_of(&ICONS)).into()
    }

    fn version(&mut self, number: u8) -> EntryVersion {
        let mut version = EntryVersion::with_uuid(uuid(number));
        let title = self.maker.one_of(&["a", "b", "c"]);
        version.set_field("Title", title.into(), self.maker.once_in(2));
        if self.maker.once_in(3) {
            let is_protected = self.maker.once_in(2);
            version.set_field("Own", self.maker.one_of(&["1", "2"]).into(), is_protected);
        }
        if self.maker.once_in(4) {
            let content = self.maker.one_of(&["one", "another one"]);
            let content = SecretBytes::from(content.as_bytes().to_vec());
            version.attachments = vec![AttachedFile {
                name: "file".into(),
                content: Attachment::new(content, self.maker.once_in(2)),
                unknown: self.unknown(),
            }];
        }
        version.custom_icon = self.icon();
        version.times = self.times();
        version.unknown = self.unknown();
        version
    }

    fn entry(&mut self, number: u8) -> Entry {
        let current = self.version(number);
        let history = if self.maker.once_in(4) {
            None
        } else {
            let count = self.maker.below(5);
            let versions = (0..count).map(|_| self.version(number)).collect();
            Some(History {
                versions,
                unknown: self.unknown(),
            })
        };
        Entry { current, history }
    }

    fn group(&mut self, number: u8) -> Group {
        let mut group = Group::with_uuid(uuid(number));
        group.name = Some(self.maker.one_of(&["x", "y", "z"]).into());
        group.times = self.times();
        group.custom_icon = self.icon();
        group.unknown = self.unknown();
        group
    }

    fn icons(&mut self) -> Option<CustomIcons> {
        let mut icons = Vec::new();
        for number in ICONS {
            if self.maker.once_in(3) {
                continue;
            }
            let image = self.maker.one_of(&["one", "two"]);
            icons.push(CustomIcon {
                uuid: Some(uuid(number)),
                data: Arc::new(SecretBytes::from(image.as_bytes().to_vec())).into(),
                last_modified: self.time(),
                name: Some(self.maker.one_of(&["a", "b"]).into()),
                unknown: self.unknown(),
            });
        }
        (!icons.is_empty()).then_some(CustomIcons {
            icons,
            unknown: self.unknown(),
        })
    }

    fn settings(&mut self, database: &mut Database) {
        let text = |own: &mut Self| Some(own.maker.one_of(&["p", "q"]).into());
        let meta = &mut database.meta;
        meta.settings_changed = self.time();
        meta.name = text(self);
        meta.name_changed = self.time();
        meta.description = text(self);
        meta.description_changed = self.time();
        meta.default_user_name = text(self);
        meta.default_user_name_changed = self.time();
        meta.recycle_bin = uuid(self.maker.one_of(&GROUPS)).into();
        meta.recycle_bin_changed = self.time();
        meta.entry_templates_group = uuid(self.maker.one_of(&GROUPS)).into();
        meta.entry_templates_group_changed = self.time();
        meta.master_key_changed = self.time();
        meta.master_key_change_forced_once = self.maker.once_in(3).into();
        meta.unknown = self.unknown();
        let items = ["one", "two"].map(|name| CustomDataItem {
            key: Some(name.into()),
            value: text(self),
            last_modified: self.time(),
            unknown: self.unknown(),
        });
        let items = items.into_iter().filter(|_| self.maker.once_in(2));
        meta.custom_data = Some(CustomData {
            items: items.collect(),
            unknown: Unknown::default(),
        });
        let (mut items, mut size) = (-1, -1);
        if self.kind.has_limits {
            items = self.maker.one_of(&[-1, 0, 1, 2, 3]);
            size = self.maker.one_of(&[-1, -1, 0, 1, 700, 1200, 1800]);
        }
        meta.history_max_items = items.into();
        meta.history_max_size = size.into();
    }

    /// Puts the objects into random groups. Each one is in a group that has
    /// got its place before.
    fn tree(&mut self, entries: Vec<Entry>, mut groups: Vec<Group>) -> Group {
        let mut top = self.group(TOP);
        for entry in entries {
            let place = self.maker.below(groups.len() + 1);
            let group = groups.get_mut(place).unwrap_or(&mut top);
            group.entries.push(entry);
        }
        while !groups.is_empty() {
            let own = groups.remove(self.maker.below(groups.len()));
            let place = self.maker.below(groups.len() + 1);
            groups.get_mut(place).unwrap_or(&mut top).groups.push(own);
        }
        top
    }

    fn records(&mut self, database: &mut Database) {
        let is_there = |database: &Database, number: u8| {
            let uuid = uuid(number);
            database.entry(uuid).is_some()
                || database.group(uuid).is_some()
                || database.meta.custom_icon(uuid).is_some()
        };
        let mut objects = Vec::new();
        for number in GROUPS.into_iter().chain(ENTRIES).chain(ICONS).chain([99]) {
            let is_wrong = is_there(database, number);
            let is_wanted = if is_wrong {
                self.kind.has_wrong_records && self.maker.once_in(6)
            } else {
                !self.maker.once_in(4)
            };
            for _ in 0..usize::from(is_wanted) + usize::from(is_wanted && self.maker.once_in(9)) {
                objects.push(DeletedObject {
                    uuid: uuid(number),
                    deleted: self.time(),
                    unknown: Unknown::default(),
                });
            }
        }
        database.deleted_objects = (!objects.is_empty()).then_some(DeletedObjects {
            objects,
            unknown: self.unknown(),
        });
    }

    /// A database that has nothing to do with another one but the identifiers.
    pub(crate) fn database(&mut self) -> Database {
        let entries: Vec<Entry> = ENTRIES
            .into_iter()
            .filter_map(|number| match self.maker.once_in(4) {
                true => None,
                false => Some(self.entry(number)),
            })
            .collect();
        let groups: Vec<Group> = GROUPS
            .into_iter()
            .filter_map(|number| match self.maker.once_in(4) {
                true => None,
                false => Some(self.group(number)),
            })
            .collect();
        let mut database = Database::new(self.tree(entries, groups));
        database.meta.custom_icons = self.icons();
        self.settings(&mut database);
        self.records(&mut database);
        self.finish(database)
    }

    /// Takes the references to missing icons away, unless they are wanted.
    fn finish(&mut self, mut database: Database) -> Database {
        if self.kind.has_missing_icons {
            return database;
        }
        let icons = database.meta.custom_icons.iter().flat_map(|all| &all.icons);
        let icons: Vec<_> = icons.filter_map(|icon| icon.uuid).collect();
        let settle = |icon: &mut Value<Uuid>| {
            if icon.get().is_some_and(|icon| !icons.contains(&icon)) {
                *icon = Value::Absent;
            }
        };
        let mut open = vec![&mut database.root];
        while let Some(group) = open.pop() {
            settle(&mut group.custom_icon);
            for entry in &mut group.entries {
                settle(&mut entry.current.custom_icon);
                let history = entry.history.iter_mut();
                let versions = history.flat_map(|history| &mut history.versions);
                versions.for_each(|version| settle(&mut version.custom_icon));
            }
            open.extend(&mut group.groups);
        }
        database
    }

    /// Another version of a database: some of its objects have another content
    /// or another place, are gone or are new.
    pub(crate) fn variant(&mut self, of: &Database) -> Database {
        let mut other = self.database();
        let mut entries = Vec::new();
        let mut groups = Vec::new();
        for number in ENTRIES {
            let own = of.entry(uuid(number)).cloned();
            let new = other.entry(uuid(number)).cloned();
            let mut entry = if self.maker.once_in(3) { new } else { own };
            if let Some(entry) = &mut entry
                && self.maker.once_in(3)
            {
                self.change(entry);
            }
            entries.extend(entry);
        }
        for number in GROUPS {
            let own = of.group(uuid(number));
            let new = other.group(uuid(number));
            let group = if self.maker.once_in(3) { new } else { own };
            groups.extend(group.map(|group| Group {
                entries: Vec::new(),
                groups: Vec::new(),
                ..group.clone()
            }));
        }
        other.root = self.tree(entries, groups);
        if self.maker.once_in(2) {
            other.meta.custom_icons.clone_from(&of.meta.custom_icons);
        }
        if self.maker.once_in(2) {
            let icons = other.meta.custom_icons.take();
            other.meta = of.meta.clone();
            other.meta.custom_icons = icons;
        }
        self.records(&mut other);
        self.finish(other)
    }

    /// Changes an entry as a program does: the old version goes to the end of
    /// the history.
    fn change(&mut self, entry: &mut Entry) {
        let new = self.version(entry.uuid().as_bytes()[0]);
        let old = std::mem::replace(&mut entry.current, new);
        let history = entry.history.get_or_insert_default();
        history.versions.push(old);
    }
}
