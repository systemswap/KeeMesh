//! Random databases, made directly as models: whatever the model can hold.
//! The same number at the start gives the same database in every run.

use std::sync::Arc;

use keemesh_core::{
    kdbx::Attachment,
    model::{
        Association, AttachedFile, AutoType, Colour, CustomData, CustomDataItem, CustomIcon,
        CustomIcons, Database, DeletedObject, DeletedObjects, Entry, EntryVersion, Field, Group,
        History, Inheritable, MemoryProtection, Meta, Time, Times, Uuid, Value, field_name,
    },
    secret::{SecretBytes, SharedText},
};

/// Characters and pieces of text that are easily damaged.
const PIECES: [&str; 28] = [
    " ", "  ", "\n", "\t", "\r", "\r\n", "a", "Z", "0", "ä", "€", "😀", "&", "<", ">", "\"", "'",
    "]]>", "&amp;", "&#0;", "<!--", "-->", "<?x", "\u{85}", "\u{2028}", "\u{FEFF}", "\u{301}", "=",
];

/// Characters that XML cannot hold.
const FORBIDDEN: [&str; 5] = ["\0", "\u{B}", "\u{1F}", "\u{FFFE}", "\u{FFFF}"];

/// Makes the same content for the same number.
pub(crate) struct Maker {
    state: u64,
    /// Whether values may be as large as their type allows, and names may be
    /// anything. Other programs cannot read all of that.
    is_extreme: bool,
    icons: Vec<Uuid>,
    contents: Vec<Attachment>,
}

impl Maker {
    pub(crate) fn new(seed: u64, is_extreme: bool) -> Self {
        let mut maker = Maker {
            state: seed,
            is_extreme,
            icons: Vec::new(),
            contents: Vec::new(),
        };
        for size in [0, 1, 20, 3000] {
            for protected in [false, true] {
                let data = maker.bytes(size);
                maker
                    .contents
                    .push(Attachment::new(SecretBytes::from(data), protected));
            }
        }
        maker
    }

    /// SplitMix64.
    fn number(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub(crate) fn below(&mut self, end: usize) -> usize {
        usize::try_from(self.number() % u64::try_from(end).unwrap()).unwrap()
    }

    fn is(&mut self) -> bool {
        self.below(2) == 0
    }

    pub(crate) fn bytes(&mut self, size: usize) -> Vec<u8> {
        (0..size).map(|_| self.number().to_le_bytes()[0]).collect()
    }

    fn maybe<T>(&mut self, make: impl FnOnce(&mut Self) -> T) -> Option<T> {
        self.is().then(|| make(self))
    }

    fn value<T>(&mut self, make: impl FnOnce(&mut Self) -> T) -> Value<T> {
        self.maybe(make).map_or(Value::Absent, Value::Known)
    }

    fn list<T>(&mut self, most: usize, mut make: impl FnMut(&mut Self) -> T) -> Vec<T> {
        (0..self.below(most + 1)).map(|_| make(self)).collect()
    }

    fn string(&mut self) -> String {
        self.list(6, |maker| PIECES[maker.below(PIECES.len())])
            .concat()
    }

    fn text(&mut self) -> SharedText {
        self.string().into()
    }

    fn uuid(&mut self) -> Uuid {
        Uuid::from_bytes(self.bytes(16).try_into().unwrap())
    }

    fn time(&mut self) -> Time {
        let number = self.number();
        Time::from_seconds(if !self.is_extreme {
            63_000_000_000 + i64::try_from(number % 1_000_000_000).unwrap()
        } else if self.is() {
            i64::from_le_bytes(number.to_le_bytes())
        } else {
            [0, -1, i64::MIN, i64::MAX][self.below(4)]
        })
    }

    /// A number from -1 up to a largest one.
    fn minus_one_or_more(&mut self, largest: i64) -> i64 {
        let largest = if self.is_extreme { largest } else { 1000 };
        let number = [-1, 0, 1, 10, largest];
        number[self.below(5)]
    }

    fn colour(&mut self) -> Colour {
        if self.is() {
            return Colour::from(SharedText::from(""));
        }
        let [red, green, blue] = self.bytes(3).try_into().unwrap();
        Colour::from_rgb([red, green, blue])
    }

    fn custom_icon(&mut self) -> Uuid {
        let index = self.below(self.icons.len());
        self.icons[index]
    }

    fn times(&mut self) -> Times {
        Times {
            created: self.value(Self::time),
            last_modified: self.value(Self::time),
            last_accessed: self.value(Self::time),
            expiry: self.value(Self::time),
            expires: self.value(Self::is),
            usage_count: self.value(|maker| {
                if maker.is_extreme && maker.is() {
                    u64::MAX
                } else {
                    3
                }
            }),
            location_changed: self.value(Self::time),
            unknown: Default::default(),
        }
    }

    fn custom_data(&mut self, has_times: bool) -> CustomData {
        let mut number = 0;
        CustomData {
            items: self.list(3, |maker| {
                number += 1;
                CustomDataItem {
                    key: Some(format!("{}{number}", maker.string()).into()),
                    value: Some(maker.text()),
                    last_modified: if has_times {
                        maker.value(Self::time)
                    } else {
                        Value::Absent
                    },
                    unknown: Default::default(),
                }
            }),
            unknown: Default::default(),
        }
    }

    fn field(&mut self, name: String) -> Field {
        let mut value = self.string();
        if self.is_extreme && self.below(4) == 0 {
            value.push_str(FORBIDDEN[self.below(FORBIDDEN.len())]);
            value.push_str(&self.string());
        }
        Field {
            name: name.into(),
            value: value.into(),
            protected: self.is(),
            unknown: Default::default(),
        }
    }

    fn version(&mut self, uuid: Uuid) -> EntryVersion {
        let mut version = EntryVersion::with_uuid(uuid);
        version.icon = self.value(|maker| u32::try_from(maker.below(1000)).unwrap());
        version.custom_icon = self.value(Self::custom_icon);
        version.foreground = self.maybe(Self::colour);
        version.background = self.maybe(Self::colour);
        version.override_url = self.maybe(Self::text);
        version.quality_check = self.value(Self::is);
        version.tags = self.maybe(Self::text);
        version.previous_parent = self.value(Self::uuid);
        version.times = self.maybe(Self::times);
        for name in field_name::STANDARD {
            if self.is() {
                version.fields.push(self.field(name.into()));
            }
        }
        for number in 0..self.below(3) {
            let name = format!("{}{number}", self.string());
            let place = self.below(version.fields.len() + 1);
            version.fields.insert(place, self.field(name));
        }
        let mut number = 0;
        version.attachments = self.list(3, |maker| {
            number += 1;
            let content = maker.below(maker.contents.len());
            AttachedFile {
                name: format!("{}{number}", maker.string()).into(),
                content: maker.contents[content].clone(),
                unknown: Default::default(),
            }
        });
        version.auto_type = self.maybe(|maker| AutoType {
            enabled: maker.value(Self::is),
            obfuscation: maker.value(|maker| i32::try_from(maker.below(2)).unwrap()),
            default_sequence: maker.maybe(Self::text),
            associations: maker.list(3, |maker| Association {
                window: Some(maker.text()),
                sequence: Some(maker.text()),
                unknown: Default::default(),
            }),
            unknown: Default::default(),
        });
        version.custom_data = self.maybe(|maker| maker.custom_data(false));
        // Names every part, so that a new one cannot be forgotten above.
        let EntryVersion {
            uuid: _,
            icon: _,
            custom_icon: _,
            foreground: _,
            background: _,
            override_url: _,
            quality_check: _,
            tags: _,
            previous_parent: _,
            times: _,
            fields: _,
            attachments: _,
            auto_type: _,
            custom_data: _,
            unknown: _,
        } = &version;
        version
    }

    fn entry(&mut self) -> Entry {
        let uuid = self.uuid();
        let mut entry = Entry::with_uuid(uuid);
        entry.current = self.version(uuid);
        entry.history = self.maybe(|maker| History {
            versions: maker.list(3, |maker| maker.version(uuid)),
            unknown: Default::default(),
        });
        entry
    }

    /// An entry with so many earlier versions. All of them have a time, and
    /// some the same one. Its icons are in no database.
    pub(crate) fn entry_with_history(&mut self, count: usize) -> Entry {
        self.icons = vec![self.uuid()];
        let mut entry = self.entry();
        let uuid = entry.uuid();
        let versions = (0..count).map(|_| {
            let mut version = self.version(uuid);
            let seconds = i64::try_from(self.below(8)).unwrap();
            let time = Time::from_seconds(63_700_000_000 + seconds * 100);
            let times = version.times.get_or_insert_default();
            times.last_modified = time.into();
            version
        });
        let versions = versions.collect();
        // It has replaced them all, so it is the newest one.
        let times = entry.current.times.get_or_insert_default();
        times.last_modified = Time::from_seconds(63_700_001_000).into();
        entry.history = Some(History {
            versions,
            unknown: Default::default(),
        });
        entry
    }

    fn group(&mut self, depth: usize) -> Group {
        let inherits = |maker: &mut Self| {
            [Inheritable::Inherit, Inheritable::Yes, Inheritable::No][maker.below(3)]
        };
        let mut group = Group::with_uuid(self.uuid());
        // The crate asks for a name.
        group.name = self.maybe(Self::text);
        if !self.is_extreme {
            group.name = Some(self.text());
        }
        group.notes = self.maybe(Self::text);
        group.icon = self.value(|maker| u32::try_from(maker.below(1000)).unwrap());
        group.custom_icon = self.value(Self::custom_icon);
        group.times = self.maybe(Self::times);
        group.expanded = self.value(Self::is);
        group.default_auto_type_sequence = self.maybe(Self::text);
        group.auto_type_enabled = self.value(inherits);
        group.searching_enabled = self.value(inherits);
        group.last_top_visible_entry = self.value(Self::uuid);
        group.previous_parent = self.value(Self::uuid);
        group.tags = self.maybe(Self::text);
        group.custom_data = self.maybe(|maker| maker.custom_data(false));
        group.entries = self.list(3, Self::entry);
        if depth > 0 {
            group.groups = self.list(3, |maker| maker.group(depth - 1));
        }
        // As above.
        let Group {
            uuid: _,
            name: _,
            notes: _,
            icon: _,
            custom_icon: _,
            times: _,
            expanded: _,
            default_auto_type_sequence: _,
            auto_type_enabled: _,
            searching_enabled: _,
            last_top_visible_entry: _,
            previous_parent: _,
            tags: _,
            custom_data: _,
            entries: _,
            groups: _,
            unknown: _,
        } = &group;
        group
    }

    fn meta(&mut self) -> Meta {
        let icons = self.icons.clone();
        Meta {
            generator: self.maybe(Self::text),
            settings_changed: self.value(Self::time),
            name: self.maybe(Self::text),
            name_changed: self.value(Self::time),
            description: self.maybe(Self::text),
            description_changed: self.value(Self::time),
            default_user_name: self.maybe(Self::text),
            default_user_name_changed: self.value(Self::time),
            maintenance_history_days: self.value(
                |maker| {
                    if maker.is_extreme { u32::MAX } else { 365 }
                },
            ),
            colour: self.maybe(Self::colour),
            master_key_changed: self.value(Self::time),
            master_key_change_recommended: self.value(|maker| maker.minus_one_or_more(i64::MAX)),
            master_key_change_forced: self.value(|maker| maker.minus_one_or_more(i64::MAX)),
            master_key_change_forced_once: self.value(Self::is),
            memory_protection: self.maybe(|maker| MemoryProtection {
                title: maker.value(Self::is),
                user_name: maker.value(Self::is),
                password: maker.value(Self::is),
                url: maker.value(Self::is),
                notes: maker.value(Self::is),
                unknown: Default::default(),
            }),
            custom_icons: Some(CustomIcons {
                icons: icons
                    .into_iter()
                    .map(|uuid| CustomIcon {
                        uuid: Some(uuid),
                        data: Arc::new(SecretBytes::from(self.bytes(50))).into(),
                        name: self.maybe(Self::text),
                        last_modified: self.value(Self::time),
                        unknown: Default::default(),
                    })
                    .collect(),
                unknown: Default::default(),
            }),
            recycle_bin_enabled: self.value(Self::is),
            recycle_bin: self.value(Self::uuid),
            recycle_bin_changed: self.value(Self::time),
            entry_templates_group: self.value(Self::uuid),
            entry_templates_group_changed: self.value(Self::time),
            history_max_items: self
                .value(|maker| i32::try_from(maker.minus_one_or_more(i32::MAX.into())).unwrap()),
            history_max_size: self.value(|maker| maker.minus_one_or_more(i64::MAX)),
            last_selected_group: self.value(Self::uuid),
            last_top_visible_group: self.value(Self::uuid),
            custom_data: self.maybe(|maker| maker.custom_data(true)),
            unknown: Default::default(),
        }
    }

    pub(crate) fn database(&mut self) -> Database {
        self.icons = (0..=self.below(3)).map(|_| self.uuid()).collect();
        let mut database = Database::new(self.group(3));
        database.meta = self.meta();
        database.deleted_objects = self.maybe(|maker| DeletedObjects {
            objects: maker.list(3, |maker| DeletedObject {
                uuid: maker.uuid(),
                deleted: maker.time().into(),
                unknown: Default::default(),
            }),
            unknown: Default::default(),
        });
        database
    }
}
