//! Everything that a user can do with a database.

use keemesh_core::{
    edit::{self, GroupProperties, ProtectedFields},
    kdbx::Attachment,
    model::{EntryVersion, Time, Uuid},
    secret::SecretBytes,
};

use crate::book::Content;

/// Random numbers that are the same in every run.
pub(crate) struct Dice(u64);

impl Dice {
    pub(crate) fn new(seed: u64) -> Self {
        // So that neighbours have nothing in common.
        let mut dice = Self(seed.wrapping_mul(0xD134_2543_DE82_EF95) ^ 0x5851_F42D_4C95_7F2D);
        dice.number();
        dice
    }

    fn number(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11
    }

    pub(crate) fn below(&mut self, end: usize) -> usize {
        usize::try_from(self.number() % u64::try_from(end).unwrap()).unwrap()
    }

    pub(crate) fn once_in(&mut self, times: usize) -> bool {
        self.below(times) == 0
    }

    pub(crate) fn one_of<T: Clone>(&mut self, all: &[T]) -> Option<T> {
        (!all.is_empty()).then(|| all[self.below(all.len())].clone())
    }
}

/// What the plays of a run are like.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Rules {
    /// Whether the clocks of the devices are right. Then the last one has his will.
    pub(crate) has_right_clocks: bool,
    /// Whether histories are limited at times.
    pub(crate) has_limits: bool,
    /// Whether calls fail.
    pub(crate) has_faults: bool,
    /// Whether an older file comes back at a place or on a device.
    pub(crate) has_old_files: bool,
}

/// Nothing goes wrong.
pub(crate) const QUIET: Rules = Rules {
    has_right_clocks: true,
    has_limits: false,
    has_faults: false,
    has_old_files: false,
};

/// One thing that a user does. Returns its name and the entry whose content it has
/// changed, or `None` if it was not possible.
pub(crate) fn act(
    dice: &mut Dice,
    content: &mut Content,
    now: Time,
    number: usize,
    rules: Rules,
) -> Option<(&'static str, Option<Uuid>)> {
    let database = &mut content.database;
    let entries: Vec<Uuid> = database.entries().map(|entry| entry.uuid()).collect();
    let groups: Vec<Uuid> = database.groups().map(|group| group.uuid).collect();
    let inner: Vec<Uuid> = groups
        .iter()
        .copied()
        .filter(|it| *it != database.root.uuid)
        .collect();
    let icons = database.meta.custom_icons.iter().flat_map(|all| &all.icons);
    let icons: Vec<Uuid> = icons.filter_map(|icon| icon.uuid).collect();
    let text = format!("text {number}");
    let image = || SecretBytes::from(format!("image {number}").into_bytes());
    let any = |dice: &mut Dice| {
        let all = if dice.once_in(3) { &inner } else { &entries };
        dice.one_of(all)
    };
    let done = match dice.below(34) {
        0..5 => {
            let mut version = EntryVersion::with_uuid(Uuid::new_random().unwrap());
            version.set_field("Title", text.into(), false);
            let uuid = version.uuid;
            let group = dice.one_of(&groups)?;
            edit::add_entry(database, group, version, now).unwrap();
            ("new entry", Some(uuid))
        }
        5..7 => {
            let properties = GroupProperties {
                name: text.into(),
                ..GroupProperties::default()
            };
            let group = dice.one_of(&groups)?;
            edit::add_group(database, group, &properties, now).ok()?;
            ("new group", None)
        }
        7..14 => {
            let entry = dice.one_of(&entries)?;
            let mut version = database.entry(entry)?.current.clone();
            let name = dice.one_of(&["Title", "Password", "Notes", "Own"])?;
            version.set_field(name, text.into(), name == "Password");
            edit::change_entry(database, entry, version, now).unwrap();
            ("change", Some(entry))
        }
        14..17 => {
            let entry = dice.one_of(&entries)?;
            let mut version = database.entry(entry)?.current.clone();
            if dice.once_in(4) && !version.attachments.is_empty() {
                version.attachments.clear();
            } else {
                // The same name all the time, with another content.
                let data = SecretBytes::from(text.into_bytes());
                version.set_attachment("file", Attachment::new(data, dice.once_in(2)));
            }
            edit::change_entry(database, entry, version, now).unwrap();
            ("attachment", Some(entry))
        }
        17..19 => {
            let entry = dice.one_of(&entries)?;
            let icon = dice.one_of(&icons)?;
            let mut version = database.entry(entry)?.current.clone();
            version.custom_icon = icon.into();
            let is_new = edit::change_entry(database, entry, version, now).unwrap();
            ("icon of an entry", is_new.then_some(entry))
        }
        19..22 => {
            let group = dice.one_of(&groups)?;
            edit::move_to(database, any(dice)?, group, None, now).ok()?;
            ("move", None)
        }
        22 | 23 => {
            let object = any(dice)?;
            let deletion = edit::delete(database, object, "Bin", now).ok()?;
            if deletion != edit::Deletion::Recycled {
                return None;
            }
            ("into the recycle bin", None)
        }
        24 => {
            edit::delete_permanently(database, any(dice)?, now).ok()?;
            ("delete for good", None)
        }
        25 => {
            edit::empty_recycle_bin(database, now).ok()?;
            ("empty the recycle bin", None)
        }
        26 => {
            let entry = dice.one_of(&entries)?;
            let count = database.entry(entry)?.earlier_versions().len();
            let index = dice.below(count.max(1));
            let is_new = edit::restore_version(database, entry, index, now).ok()?;
            ("restore a version", is_new.then_some(entry))
        }
        27 => {
            let group = dice.one_of(&inner)?;
            let mut properties = GroupProperties::of(database.group(group)?).unwrap();
            properties.name = text.into();
            properties.custom_icon = dice.one_of(&icons);
            edit::change_group(database, group, &properties, now).unwrap();
            ("change a group", None)
        }
        28 => {
            edit::add_icon(database, image(), "icon", now).unwrap();
            ("new icon", None)
        }
        29 => {
            edit::replace_icon_image(database, dice.one_of(&icons)?, image(), now).unwrap();
            ("another image", None)
        }
        30 => {
            let icon = dice.one_of(&icons)?;
            let other = dice.one_of(&icons).filter(|other| *other != icon);
            edit::delete_icons(database, &[icon], other, now).unwrap();
            ("delete an icon", None)
        }
        31 => match dice.below(4) {
            0 => {
                let is_on = !database.meta.is_recycle_bin_enabled();
                edit::set_recycle_bin_enabled(database, is_on, now);
                ("recycle bin on or off", None)
            }
            1 => {
                edit::set_recycle_bin(database, dice.one_of(&inner), now).unwrap();
                ("another recycle bin", None)
            }
            _ => {
                edit::set_entry_templates_group(database, dice.one_of(&inner), now).unwrap();
                ("template group", None)
            }
        },
        32 => match dice.below(4) {
            0 => {
                edit::set_name(database, &text, now).unwrap();
                ("name", None)
            }
            1 => {
                edit::set_description(database, &text, now).unwrap();
                ("description", None)
            }
            2 => {
                edit::set_default_user_name(database, &text, now).unwrap();
                ("user name", None)
            }
            _ => {
                let fields = ProtectedFields {
                    title: dice.once_in(2),
                    ..ProtectedFields::of(&database.meta)
                };
                edit::set_memory_protection(database, fields, now);
                ("protected fields", None)
            }
        },
        _ => {
            if !rules.has_limits {
                return None;
            }
            let items = dice.one_of(&[None, Some(0), Some(1), Some(3), Some(10)])?;
            edit::set_history_limits(database, items, None, now);
            ("history limits", None)
        }
    };
    Some(done)
}
