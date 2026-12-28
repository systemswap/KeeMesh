//! Chooses the version of the format for a database.

use crate::{
    kdbx::FormatVersion,
    model::{CustomData, CustomIcon, Database, Entry, EntryVersion, Group},
};

/// The version with which a database is written (KDBX-01).
///
/// It is the lowest version of KDBX 4 that has a place for the content, as in
/// the original: programs that know only 4.0 can still read most files. What
/// needs 4.1 is
///
/// * a tag at a group,
/// * an entry, or an earlier version of one, whose password is not checked
///   for its quality,
/// * a custom icon with a name or a time,
/// * an item of custom data of the database with a time.
///
/// The original does not look at earlier versions of an entry: it writes 4.0
/// and drops their setting for the check.
///
/// The previous group of a moved object also came with 4.1. It is written in
/// every version, because programs that do not know it pass over it, and it
/// is no reason for 4.1.
///
/// A file with a newer version than those this program knows keeps its
/// version (KDBX-04). Its unknown content is written back, and a lower number
/// would claim that every program for 4.1 understands all of it.
#[must_use]
pub fn version_for(database: &Database, current: FormatVersion) -> FormatVersion {
    if current.major == 4 && current.is_newer() {
        current
    } else if needs_4_1(database) {
        FormatVersion::V4_1
    } else {
        FormatVersion::V4_0
    }
}

fn needs_4_1(database: &Database) -> bool {
    let meta = &database.meta;
    let mut icons = meta.custom_icons.iter().flat_map(|all| &all.icons);
    icons.any(is_described)
        || meta.custom_data.as_ref().is_some_and(has_time)
        || database.groups().any(|group: &Group| {
            group.tag_texts().next().is_some()
                || group
                    .entries
                    .iter()
                    .flat_map(Entry::versions)
                    .any(|version: &EntryVersion| !version.is_quality_checked())
        })
}

fn is_described(icon: &CustomIcon) -> bool {
    icon.name.as_ref().is_some_and(|name| !name.is_empty()) || icon.last_modified.known().is_some()
}

fn has_time(data: &CustomData) -> bool {
    let mut items = data.items.iter();
    items.any(|item| item.last_modified.known().is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CustomDataItem, CustomIcons, History, Time, Unknown, Uuid, Value};

    fn database() -> Database {
        let mut root = Group::with_uuid(Uuid::from_bytes([1; 16]));
        let mut entry = Entry::with_uuid(Uuid::from_bytes([2; 16]));
        entry.history = Some(History {
            versions: vec![EntryVersion::with_uuid(entry.uuid())],
            unknown: Unknown::default(),
        });
        root.entries.push(entry);
        root.groups
            .push(Group::with_uuid(Uuid::from_bytes([3; 16])));
        Database::new(root)
    }

    fn with(change: impl Fn(&mut Database)) -> FormatVersion {
        let mut database = database();
        change(&mut database);
        version_for(&database, FormatVersion::V4_1)
    }

    fn icon(name: Option<&str>, last_modified: Value<Time>) -> CustomIcons {
        CustomIcons {
            icons: vec![CustomIcon {
                name: name.map(Into::into),
                last_modified,
                ..CustomIcon::default()
            }],
            unknown: Unknown::default(),
        }
    }

    fn data(last_modified: Value<Time>) -> CustomData {
        CustomData {
            items: vec![CustomDataItem {
                last_modified,
                ..CustomDataItem::default()
            }],
            unknown: Unknown::default(),
        }
    }

    #[test]
    fn exactly_four_things_need_4_1() {
        let time = || Value::from(Time::from_seconds(0));
        assert_eq!(with(|_| {}), FormatVersion::V4_0);
        for reason in [
            with(|db| db.root.groups[0].set_tags(&["a"]).unwrap()),
            with(|db| db.root.entries[0].current.quality_check = false.into()),
            with(|db| {
                let history = db.root.entries[0].history.as_mut().unwrap();
                history.versions[0].quality_check = false.into();
            }),
            with(|db| db.meta.custom_icons = Some(icon(Some("a"), Value::Absent))),
            with(|db| db.meta.custom_icons = Some(icon(None, time()))),
            with(|db| db.meta.custom_data = Some(data(time()))),
        ] {
            assert_eq!(reason, FormatVersion::V4_1);
        }
    }

    #[test]
    fn what_says_nothing_or_does_not_count_needs_nothing() {
        let time = || Value::from(Time::from_seconds(0));
        for other in [
            with(|db| db.root.tags = Some(" ; ,".into())),
            with(|db| db.root.entries[0].current.set_tags(&["a"]).unwrap()),
            with(|db| db.root.entries[0].current.quality_check = true.into()),
            with(|db| {
                db.root.entries[0].current.quality_check = Value::Unreadable("no".into());
            }),
            with(|db| {
                db.root.previous_parent = Uuid::from_bytes([9; 16]).into();
                db.root.entries[0].current.previous_parent = Uuid::from_bytes([9; 16]).into();
            }),
            with(|db| db.meta.custom_icons = Some(icon(Some(""), Value::Absent))),
            with(|db| {
                db.meta.custom_icons = Some(icon(None, Value::Unreadable("x".into())));
            }),
            with(|db| db.meta.custom_data = Some(data(Value::Absent))),
            with(|db| db.root.custom_data = Some(data(time()))),
            with(|db| db.root.entries[0].current.custom_data = Some(data(time()))),
        ] {
            assert_eq!(other, FormatVersion::V4_0);
        }
    }

    #[test]
    fn only_a_newer_version_of_4_is_kept() {
        let database = database();
        let newer = FormatVersion { major: 4, minor: 2 };
        assert_eq!(version_for(&database, newer), newer);
        for current in [
            FormatVersion::V3_1,
            FormatVersion::V4_0,
            FormatVersion::V4_1,
        ] {
            assert_eq!(version_for(&database, current), FormatVersion::V4_0);
        }
    }
}
