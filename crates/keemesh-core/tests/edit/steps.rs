//! One random change of a database.

use keemesh_core::{
    Error,
    edit::{
        Deletion, GroupProperties, ProtectedFields, add_entry, add_group, add_icon, change_entry,
        change_group, delete, delete_icons, delete_permanently, empty_recycle_bin, icon_uses,
        move_to, new_entry, recycle_bin, remove_unused_icons, remove_versions, rename_icon,
        replace_icon_image, restore_version, set_colour, set_default_user_name, set_history_limits,
        set_memory_protection, set_name, set_recycle_bin, set_recycle_bin_enabled,
    },
    error::EditProblem,
    model::{
        Association, AutoType, Colour, CustomData, CustomDataItem, Database, EntryVersion, Group,
        Inheritable, Time, Uuid, Value,
    },
    secret::SecretBytes,
};

use crate::{
    example::at,
    maker::{Maker, contents},
};

/// What a change was meant to do. Everything else has to stay as it is.
#[derive(Debug, Clone)]
pub(crate) enum Kind {
    /// A setting of the database.
    Setting,
    /// New limits for all histories.
    Limits,
    /// A new entry or group.
    Added(Option<Uuid>),
    /// The new content of an entry, if it is known before.
    Content(Uuid, Option<Box<EntryVersion>>),
    /// Fewer versions in the history of an entry.
    History(Uuid),
    /// The properties of a group.
    Properties(Uuid),
    /// Another place, perhaps in a new recycle bin.
    Place(Uuid),
    /// Objects that are gone for good.
    Gone(Vec<Uuid>),
    /// A new icon or another name or image.
    Icon,
    /// Icons that are gone, and what is used instead.
    IconsGone(Vec<Uuid>, Option<Uuid>),
}

pub(crate) struct Step {
    pub(crate) name: &'static str,
    pub(crate) kind: Kind,
    /// Whether something has changed.
    pub(crate) result: Result<bool, Error>,
}

fn icons(database: &Database) -> Vec<Uuid> {
    let icons = database.meta.custom_icons.iter().flat_map(|all| &all.icons);
    icons.filter_map(|icon| icon.uuid).collect()
}

/// Everything in a group, and the group.
pub(crate) fn all_in(group: &Group) -> Vec<Uuid> {
    let mut out = vec![group.uuid];
    out.extend(group.entries.iter().map(|entry| entry.uuid()));
    out.extend(group.groups.iter().flat_map(all_in));
    out
}

/// The group that is the deepest in the tree.
fn deepest(group: &Group, depth: usize) -> (usize, Uuid) {
    let inner = group.groups.iter().map(|group| deepest(group, depth + 1));
    let deepest = inner.max_by_key(|(depth, _)| *depth);
    deepest.unwrap_or((depth, group.uuid))
}

impl Maker {
    /// Rarely one that does not exist.
    fn choose(&mut self, all: &[Uuid]) -> Uuid {
        if all.is_empty() || self.once_in(30) {
            self.uuid()
        } else {
            self.one_of(all)
        }
    }

    fn a_group(&mut self, database: &Database) -> Uuid {
        if self.once_in(6) {
            return deepest(&database.root, 1).1;
        }
        let groups: Vec<Uuid> = database.groups().map(|group| group.uuid).collect();
        self.choose(&groups)
    }

    fn an_entry(&mut self, database: &Database) -> Uuid {
        let entries: Vec<Uuid> = database.entries().map(|entry| entry.uuid()).collect();
        self.choose(&entries)
    }

    fn an_object(&mut self, database: &Database) -> Uuid {
        if self.once_in(2) {
            self.a_group(database)
        } else {
            self.an_entry(database)
        }
    }

    fn icon_or_none(&mut self, database: &Database) -> Value<Uuid> {
        match self.below(3) {
            0 => Value::Absent,
            _ => self.choose(&icons(database)).into(),
        }
    }

    /// Changes something in a version, or nothing.
    fn edit(&mut self, version: &mut EntryVersion, database: &Database) {
        for _ in 0..self.below(4) {
            let text = self.text();
            match self.below(16) {
                0..3 => {
                    let names = [
                        "Title", "UserName", "Password", "URL", "Notes", "Own 0", "New",
                    ];
                    let is_protected = self.once_in(2);
                    version.set_field(self.one_of(&names), text.into(), is_protected);
                }
                3 => {
                    let index = self.below(version.fields.len() + 1);
                    if index < version.fields.len() {
                        version.fields.remove(index);
                    }
                }
                4 => {
                    let content = self.one_of(&contents());
                    version.set_attachment(self.one_of(&["file 0", "new"]), content);
                }
                5 => drop(version.attachments.pop()),
                6 => version.set_tags(&[text.as_str(), "tag"]).unwrap(),
                7 => version.icon = u32::try_from(self.below(69)).unwrap().into(),
                8 => version.custom_icon = self.icon_or_none(database),
                9 => {
                    let [red, green, blue, ..] = self.number().to_le_bytes();
                    version.foreground = Some(Colour::from_rgb([red, green, blue]));
                }
                10 => {
                    let times = version.times.get_or_insert_default();
                    times.expires = self.once_in(2).into();
                    times.expiry = at(i64::try_from(self.below(99)).unwrap()).into();
                }
                11 => {
                    let auto_type: &mut AutoType = version.auto_type.get_or_insert_default();
                    auto_type.associations.push(Association {
                        window: Some(text.into()),
                        sequence: Some("{TITLE}".into()),
                        ..Association::default()
                    });
                }
                12 => match self.below(6) {
                    0 => version.icon = Value::Absent,
                    1 => version.foreground = None,
                    2 => version.override_url = None,
                    3 => version.quality_check = Value::Absent,
                    4 => version.tags = None,
                    _ => version.times.get_or_insert_default().expiry = Value::Absent,
                },
                // A text that can have been a secret, at another place.
                13 => version.override_url = version.tags.clone(),
                14 => version.tags = version.override_url.clone(),
                _ => {
                    let data: &mut CustomData = version.custom_data.get_or_insert_default();
                    data.items.push(CustomDataItem {
                        key: Some(format!("new {}", self.number()).into()),
                        value: Some(text.into()),
                        ..CustomDataItem::default()
                    });
                }
            }
        }
    }

    fn properties(
        &mut self,
        mut properties: GroupProperties,
        database: &Database,
    ) -> GroupProperties {
        for _ in 0..self.below(3) {
            match self.below(6) {
                0 | 1 => properties.name = self.text().into(),
                2 => properties.notes = self.text().into(),
                3 => properties.custom_icon = self.icon_or_none(database).get(),
                4 => properties.searching_enabled = Inheritable::No,
                _ => properties.tags = vec![self.text().into(), "tag".into()],
            }
        }
        properties
    }

    /// Changes something.
    pub(crate) fn step(&mut self, database: &mut Database, now: Time) -> Step {
        match self.below(26) {
            0..3 => self.add(database, now),
            3..8 => self.change_content(database, now),
            8..11 => self.change_history(database, now),
            11..15 => {
                let (mut object, mut group) = (self.an_object(database), self.a_group(database));
                if self.once_in(5)
                    && let Some(last) = database.root.groups.last()
                {
                    (object, group) = (last.uuid, deepest(&database.root, 1).1);
                }
                let position = self.below(9);
                let position = (position < 6).then_some(position);
                let result = move_to(database, object, group, position, now);
                Step {
                    name: "move",
                    kind: Kind::Place(object),
                    result,
                }
            }
            15..18 => {
                let object = self.an_object(database);
                let result = delete(database, object, "Bin", now);
                Step {
                    name: "delete",
                    kind: Kind::Place(object),
                    result: result.map(|deletion| deletion == Deletion::Recycled),
                }
            }
            18 | 19 => self.delete_for_good(database, now),
            20 | 21 => self.set(database, now),
            _ => self.change_icons(database, now),
        }
    }

    fn add(&mut self, database: &mut Database, now: Time) -> Step {
        let is_group = self.once_in(3);
        let group = if is_group && self.once_in(3) {
            deepest(&database.root, 1).1
        } else {
            self.a_group(database)
        };
        let (name, result) = if is_group {
            let properties = self.properties(GroupProperties::default(), database);
            ("add group", add_group(database, group, &properties, now))
        } else {
            let mut version = new_entry(database).unwrap();
            // The identifiers are the only random numbers of the core here.
            version.uuid = self.uuid();
            self.edit(&mut version, database);
            ("add entry", add_entry(database, group, version, now))
        };
        Step {
            name,
            kind: Kind::Added(result.clone().ok()),
            result: result.map(|_| true),
        }
    }

    fn change_content(&mut self, database: &mut Database, now: Time) -> Step {
        if self.once_in(5) {
            let group = self.a_group(database);
            let before = database
                .group(group)
                .map(|group| GroupProperties::of(group).unwrap());
            let properties = self.properties(before.unwrap_or_default(), database);
            return Step {
                name: "change group",
                kind: Kind::Properties(group),
                result: change_group(database, group, &properties, now),
            };
        }
        let entry = self.an_entry(database);
        let version = database.entry(entry).map(|entry| entry.current.clone());
        let mut version = version.unwrap_or_else(|| new_entry(database).unwrap());
        self.edit(&mut version, database);
        Step {
            name: "change entry",
            kind: Kind::Content(entry, Some(Box::new(version.clone()))),
            result: change_entry(database, entry, version, now),
        }
    }

    fn change_history(&mut self, database: &mut Database, now: Time) -> Step {
        let entry = self.an_entry(database);
        if self.once_in(3) {
            let limit = at(-i64::try_from(self.below(8000)).unwrap());
            let is_old = |version: &EntryVersion| {
                let times = version.times.as_ref();
                times.is_some_and(|times| times.last_modified.get_or(limit) < limit)
            };
            let count = |database: &Database| {
                let versions = database
                    .entries()
                    .map(|entry| entry.earlier_versions().len());
                versions.sum::<usize>()
            };
            let before = count(database);
            let result = remove_versions(database, entry, is_old, now);
            let gone = before - count(database);
            assert!(result.clone().map_or(gone == 0, |removed| removed == gone));
            return Step {
                name: "remove versions",
                kind: Kind::History(entry),
                result: result.map(|count| count > 0),
            };
        }
        let index = self.below(4);
        let before = database.entry(entry);
        let version = before.and_then(|entry| entry.earlier_versions().get(index));
        let version = version.cloned().map(Box::new);
        Step {
            name: "restore version",
            kind: Kind::Content(entry, version),
            result: restore_version(database, entry, index, now),
        }
    }

    fn delete_for_good(&mut self, database: &mut Database, now: Time) -> Step {
        if self.once_in(3) {
            let mut gone = recycle_bin(database).map(all_in).unwrap_or_default();
            if !gone.is_empty() {
                gone.remove(0);
            }
            let result = empty_recycle_bin(database, now);
            match &result {
                // Of a damaged database, see the rules.
                Err(Error::Edit(EditProblem::RepeatedIdentifier)) => {}
                result => assert_eq!(result, &Ok(gone.len())),
            }
            return Step {
                name: "empty recycle bin",
                kind: Kind::Gone(gone),
                result: result.map(|count| count > 0),
            };
        }
        // Mostly an entry, otherwise little would be left.
        let object = if self.once_in(3) {
            self.a_group(database)
        } else {
            self.an_entry(database)
        };
        let gone = database.group(object).map_or(vec![object], all_in);
        Step {
            name: "delete permanently",
            kind: Kind::Gone(gone),
            result: delete_permanently(database, object, now).map(|()| true),
        }
    }

    fn set(&mut self, database: &mut Database, now: Time) -> Step {
        let text = self.text();
        let is_on = self.once_in(2);
        let (name, result) = match self.below(8) {
            0 => ("name", set_name(database, &text, now)),
            1 => ("user name", set_default_user_name(database, &text, now)),
            2 => {
                let is_enabled = !self.once_in(4);
                let result = set_recycle_bin_enabled(database, is_enabled, now);
                ("recycle bin enabled", Ok(result))
            }
            3 => {
                let group = self.a_group(database);
                ("recycle bin", set_recycle_bin(database, Some(group), now))
            }
            4 => ("colour", Ok(set_colour(database, Some([1, 2, 3]), now))),
            5 => {
                let fields = ProtectedFields {
                    title: is_on,
                    ..ProtectedFields::of(&database.meta)
                };
                (
                    "protection",
                    Ok(set_memory_protection(database, fields, now)),
                )
            }
            _ => {
                let meta = &database.meta;
                let (mut items, mut size) = (meta.history_max_items(), meta.history_max_size());
                if !self.once_in(3) {
                    items = self.one_of(&[None, Some(0), Some(1), Some(3), Some(10)]);
                    size = self.one_of(&[None, Some(700), Some(1500), Some(1 << 20)]);
                }
                let before = database.clone();
                set_history_limits(database, items, size, now);
                return Step {
                    name: "history limits",
                    kind: Kind::Limits,
                    result: Ok(*database != before),
                };
            }
        };
        Step {
            name,
            kind: Kind::Setting,
            result,
        }
    }

    fn change_icons(&mut self, database: &mut Database, now: Time) -> Step {
        let icon = self.choose(&icons(database));
        let image = SecretBytes::from(self.number().to_le_bytes().to_vec());
        let (name, result) = match self.below(6) {
            0 | 1 => (
                "add icon",
                add_icon(database, image, "icon", now).map(|_| true),
            ),
            2 => {
                let name = self
                    .one_of(&["a", "b", "too long".repeat(9).as_str()])
                    .to_owned();
                ("rename icon", rename_icon(database, icon, &name, now))
            }
            3 => (
                "replace image",
                replace_icon_image(database, icon, image, now),
            ),
            4 => {
                let uses = icon_uses(database).unwrap().into_iter();
                let unused = uses.filter(|(_, uses)| uses.is_unused());
                let unused = unused.map(|(icon, _)| icon).collect();
                return Step {
                    name: "remove unused icons",
                    kind: Kind::IconsGone(unused, None),
                    result: remove_unused_icons(database, now).map(|count| count > 0),
                };
            }
            _ => {
                let mut unwanted = vec![icon];
                if self.once_in(2) {
                    unwanted.push(self.choose(&icons(database)));
                }
                let replacement = self.choose(&icons(database));
                let replacement = self.once_in(2).then_some(replacement);
                let result = delete_icons(database, &unwanted, replacement, now);
                return Step {
                    name: "delete icons",
                    kind: Kind::IconsGone(unwanted, replacement),
                    result: result.map(|()| true),
                };
            }
        };
        Step {
            name,
            kind: Kind::Icon,
            result,
        }
    }
}
