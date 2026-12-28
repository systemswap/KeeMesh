//! The history of an entry: what has changed when, and two versions side by
//! side (UI-54). What counts as a difference is decided by the core.

use std::collections::BTreeSet;

use keemesh_core::{
    Result,
    edit::{self, EntryPart},
    model::{Database, Entry, EntryVersion, Time, field_name},
    secret::SharedText,
    totp,
};

use super::STANDARD_ORDER;

/// A version in the list, the current one first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VersionRow {
    /// The number of an earlier version for the functions of the core. `None`
    /// for the current version.
    pub(crate) index: Option<usize>,
    pub(crate) time: Option<Time>,
    /// What is different from the version before.
    pub(crate) changes: Vec<EntryPart>,
    pub(crate) is_oldest: bool,
    /// The version came in because the entry was changed on two devices
    /// (SYNC-21a). No merge exists yet that could say so.
    pub(crate) is_merged: bool,
}

/// All versions of an entry.
pub(crate) fn versions(entry: &Entry) -> Result<Vec<VersionRow>> {
    let earlier = entry.earlier_versions();
    let row = |index: Option<usize>, version: &EntryVersion, before: Option<&EntryVersion>| {
        Ok(VersionRow {
            index,
            time: version
                .times
                .as_ref()
                .and_then(|times| times.last_modified.get()),
            changes: before
                .map(|before| changes(before, version))
                .transpose()?
                .unwrap_or_default(),
            is_oldest: before.is_none(),
            is_merged: false,
        })
    };
    let mut rows = vec![row(None, &entry.current, earlier.last())?];
    for (index, version) in earlier.iter().enumerate().rev() {
        let before = index.checked_sub(1).and_then(|before| earlier.get(before));
        rows.push(row(Some(index), version, before)?);
    }
    Ok(rows)
}

/// Whether the history of the entry is as long as the database allows. Older
/// versions may be gone then.
pub(crate) fn is_at_limit(database: &Database, entry: &Entry) -> bool {
    let earlier = entry.earlier_versions();
    let has_all_items = |items: u64| u64::try_from(earlier.len()).unwrap_or(u64::MAX) >= items;
    if database.meta.history_max_items().is_some_and(has_all_items) {
        return true;
    }
    // One more version of the present size would push out the oldest one.
    let size: u64 = earlier.iter().map(edit::estimated_size).sum();
    let next = size.saturating_add(edit::estimated_size(&entry.current));
    database
        .meta
        .history_max_size()
        .is_some_and(|limit| next > limit)
}

/// The differences between two versions, the standard fields first in the
/// order in which people know them.
fn changes(older: &EntryVersion, newer: &EntryVersion) -> Result<Vec<EntryPart>> {
    let mut parts = edit::differences(older, newer)?;
    parts.sort_by_key(place);
    Ok(parts)
}

/// The place of a part in a list. The rest stays as the core sorts it.
fn place(part: &EntryPart) -> usize {
    let standard = match part {
        EntryPart::Field(name) => STANDARD_ORDER.iter().position(|own| *own == name.expose()),
        _ => None,
    };
    standard.unwrap_or(STANDARD_ORDER.len())
}

/// One part of an entry in two versions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ComparedPart {
    pub(crate) part: EntryPart,
    pub(crate) earlier: Content,
    pub(crate) current: Content,
    /// Hidden until the user wants to see it, in both versions.
    pub(crate) is_protected: bool,
    pub(crate) differs: bool,
    /// Whether this part alone can be taken over. What another program has
    /// stored and this one does not know cannot: parts of it belong to other
    /// values and could stay different.
    pub(crate) is_single: bool,
}

/// What a version has in one of its parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Content {
    /// The version does not have the part.
    Missing,
    Text(SharedText),
    /// The size of an attachment in bytes.
    File(usize),
    Tags(Vec<String>),
    /// A built-in icon.
    Icon(u32),
    /// An icon that is stored in the database.
    OwnIcon,
    /// `None`: never.
    Expiry(Option<Time>),
    Switch(bool),
    /// There is something that this program cannot show.
    Something,
}

/// An earlier version beside the current one: first every part that people
/// know, then what else is different.
pub(crate) fn compare(
    database: &Database,
    earlier: &EntryVersion,
    current: &EntryVersion,
) -> Result<Vec<ComparedPart>> {
    let differences = changes(earlier, current)?;
    let mut parts = edit::members(current, earlier)?;
    parts.retain(|part| match part {
        EntryPart::Field(name) => {
            let is_empty = |version: &EntryVersion| version.text(name.expose()).is_empty();
            let is_standard = field_name::STANDARD.contains(&name.expose());
            !(is_standard && is_empty(current) && is_empty(earlier))
        }
        _ => true,
    });
    parts.sort_by_key(place);
    for part in &differences {
        if !parts.contains(part) {
            parts.push(part.clone());
        }
    }
    let compared = parts.into_iter().map(|part| {
        Ok(ComparedPart {
            earlier: Content::of(earlier, &part)?,
            current: Content::of(current, &part)?,
            is_protected: is_protected(database, &part, [earlier, current]),
            differs: differences.contains(&part),
            is_single: part != EntryPart::Unknown,
            part,
        })
    });
    compared.collect()
}

fn is_protected(database: &Database, part: &EntryPart, versions: [&EntryVersion; 2]) -> bool {
    let EntryPart::Field(name) = part else {
        return false;
    };
    let name = name.expose();
    let mut fields = versions.iter().filter_map(|version| version.field(name));
    fields.any(|field| database.is_protected(field)) || totp::is_secret_field(name)
}

impl Content {
    fn of(version: &EntryVersion, part: &EntryPart) -> Result<Self> {
        let some = |is_there: bool| {
            if is_there {
                Self::Something
            } else {
                Self::Missing
            }
        };
        Ok(match part {
            EntryPart::Field(name) => {
                let field = version.field(name.expose());
                field.map_or(Self::Missing, |field| Self::Text(field.value.clone()))
            }
            // The key stays out of sight, as in the details: whoever sees it can
            // make the codes for ever.
            EntryPart::OneTimeCode => some(!totp::stored(version)?.is_empty()),
            EntryPart::Attachment(name) => {
                let file = version.attachment(name.expose());
                file.map_or(Self::Missing, |file| Self::File(file.content.data().len()))
            }
            EntryPart::Tags => Self::Tags(version.tags()?.into_iter().map(str::to_owned).collect()),
            EntryPart::Icon if version.custom_icon().is_some() => Self::OwnIcon,
            EntryPart::Icon => Self::Icon(version.icon()),
            EntryPart::Expiry => {
                let times = version.times.as_ref().filter(|times| times.expires());
                Self::Expiry(times.and_then(|times| times.expiry.get()))
            }
            EntryPart::OverrideUrl => version
                .override_url
                .clone()
                .map_or(Self::Missing, Self::Text),
            EntryPart::QualityCheck => Self::Switch(version.is_quality_checked()),
            EntryPart::Foreground => some(version.foreground.is_some()),
            EntryPart::Background => some(version.background.is_some()),
            EntryPart::AutoType => some(version.auto_type.is_some()),
            EntryPart::CustomData => some(version.custom_data.is_some()),
            EntryPart::Unknown => Self::Something,
        })
    }
}

/// The compared parts whose values are shown because the user has asked for
/// it (SEC-30).
pub(crate) type Revealed = BTreeSet<usize>;

#[cfg(test)]
mod tests {
    use keemesh_core::{
        model::{Uuid, Value},
        totp::Setup,
    };

    use super::*;

    fn text(text: &str) -> SharedText {
        SharedText::copy_of(text).unwrap()
    }

    /// An entry with one version per change.
    fn changed(changes: &[fn(&mut EntryVersion)]) -> (Database, Uuid) {
        let time = Time::from_seconds(1_000);
        let mut database = edit::new_database("Example", "Example", time).unwrap();
        let mut version = edit::new_entry(&database).unwrap();
        version.set_field(field_name::TITLE, text("Example"), false);
        let root = database.root.uuid;
        let entry = edit::add_entry(&mut database, root, version, time).unwrap();
        for (number, change) in (1..).zip(changes) {
            let mut version = database.entry(entry).unwrap().current.clone();
            change(&mut version);
            let time = Time::from_seconds(1_000 + number);
            assert!(edit::change_entry(&mut database, entry, version, time).unwrap());
        }
        (database, entry)
    }

    fn field(name: &str) -> EntryPart {
        EntryPart::Field(text(name))
    }

    #[test]
    fn every_version_says_what_it_has_changed() {
        let (database, entry) = changed(&[
            |version| version.set_field(field_name::PASSWORD, text("first"), true),
            |version| {
                version.set_field("Another", text("x"), false);
                version.set_field(field_name::NOTES, text("a note"), false);
                version.set_field(field_name::PASSWORD, text("second"), true);
            },
        ]);
        let rows = versions(database.entry(entry).unwrap()).unwrap();
        let indexes: Vec<_> = rows.iter().map(|row| row.index).collect();
        assert_eq!(indexes, [None, Some(1), Some(0)]);
        // The password comes before the notes, and the own field last.
        let all = [
            field(field_name::PASSWORD),
            field(field_name::NOTES),
            field("Another"),
        ];
        assert_eq!(rows[0].changes, all);
        assert_eq!(rows[1].changes, [field(field_name::PASSWORD)]);
        assert_eq!(rows[2].changes, []);
        assert!(rows[2].is_oldest && !rows[1].is_oldest);
    }

    #[test]
    fn a_comparison_shows_everything_and_marks_the_differences() {
        let (database, entry) = changed(&[|version| {
            version.set_field(field_name::PASSWORD, text("first"), true);
            version.icon = Value::Known(5);
        }]);
        let entry = database.entry(entry).unwrap();
        let parts = compare(&database, &entry.earlier_versions()[0], &entry.current).unwrap();
        let find = |part: &EntryPart| parts.iter().find(|compared| compared.part == *part);
        let title = find(&field(field_name::TITLE)).unwrap();
        assert!(!title.differs && !title.is_protected);
        let password = find(&field(field_name::PASSWORD)).unwrap();
        assert!(password.differs && password.is_protected && password.is_single);
        assert_eq!(password.current, Content::Text(text("first")));
        assert_eq!(find(&EntryPart::Icon).unwrap().current, Content::Icon(5));
        // Empty in both versions, or not different and nothing people look for.
        assert_eq!(find(&field(field_name::URL)), None);
        assert_eq!(find(&EntryPart::Tags), None);
    }

    #[test]
    fn a_one_time_code_is_one_part_whose_key_is_not_shown() {
        let store: fn(&mut EntryVersion) = |version| {
            let setup = Setup::from_key("JBSWY3DPEHPK3PXP").unwrap();
            totp::store(version, &setup).unwrap();
        };
        let (database, uuid) = changed(&[store, |version| {
            let setup = Setup::from_key("GEZDGNBVGY3TQOJQ").unwrap();
            totp::store(version, &setup).unwrap();
        }]);
        let entry = database.entry(uuid).unwrap();
        assert_eq!(
            versions(entry).unwrap()[0].changes,
            [EntryPart::OneTimeCode]
        );
        let before = entry.earlier_versions()[1].clone();
        let parts = compare(&database, &before, &entry.current).unwrap();
        let code = parts.last().unwrap();
        assert_eq!(
            (&code.part, &code.current),
            (&EntryPart::OneTimeCode, &Content::Something)
        );
        assert!(code.differs && code.is_single);
        assert_eq!(parts.len(), 2);
    }

    #[test]
    fn fields_that_give_no_code_are_shown_one_by_one() {
        let (database, uuid) = changed(&[|version| {
            version.set_field("otp", text("otpauth://x"), false);
        }]);
        let entry = database.entry(uuid).unwrap();
        assert_eq!(versions(entry).unwrap()[0].changes, [field("otp")]);
        let parts = compare(&database, &entry.earlier_versions()[0], &entry.current).unwrap();
        assert!(parts.last().unwrap().is_protected);
    }

    #[test]
    fn a_full_history_is_noticed() {
        let change: fn(&mut EntryVersion) = |version| {
            let next = format!("{}x", version.text(field_name::NOTES));
            version.set_field(field_name::NOTES, text(&next), false);
        };
        let (database, entry) = changed(&[change; 9]);
        assert!(!is_at_limit(&database, database.entry(entry).unwrap()));
        let (database, entry) = changed(&[change; 12]);
        assert!(is_at_limit(&database, database.entry(entry).unwrap()));
    }
}
