//! The history of an entry: what has changed when, and two versions side by
//! side (UI-54). What counts as a difference is decided by the core.

use std::collections::BTreeSet;

use keemesh_core::{
    Result,
    edit::{self, EntryPart},
    model::{Database, Entry, EntryVersion, Field, Time, Uuid, field_name},
    secret::SharedText,
    totp,
};

use super::{STANDARD_ORDER, details::is_part_of_code};

/// A part of an entry as people know it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Part {
    /// A part as the core knows it.
    One(EntryPart),
    /// All fields with the setup of a one-time code. Programs store it in
    /// several fields at once; if only one of them were taken back, they would
    /// contradict each other.
    OneTimeCode,
}

/// A version in the list, the current one first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VersionRow {
    /// The number of an earlier version for the functions of the core. `None`
    /// for the current version.
    pub(crate) index: Option<usize>,
    pub(crate) time: Option<Time>,
    /// What is different from the version before.
    pub(crate) changes: Vec<Part>,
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
fn changes(older: &EntryVersion, newer: &EntryVersion) -> Result<Vec<Part>> {
    let has_code = has_usable_code([older, newer])?;
    let mut parts = Vec::new();
    for part in edit::differences(older, newer)? {
        add(&mut parts, Part::of(part, has_code));
    }
    parts.sort_by_key(Part::place);
    Ok(parts)
}

/// Whether there is a one-time code in one of the versions, and none that
/// this program cannot use. Fields that it does not understand are shown one
/// by one.
fn has_usable_code(versions: [&EntryVersion; 2]) -> Result<bool> {
    let mut has_code = false;
    for version in versions {
        let stored = totp::stored(version)?;
        if stored.iter().any(|stored| stored.setup.is_err()) {
            return Ok(false);
        }
        has_code |= !stored.is_empty();
    }
    Ok(has_code)
}

fn add(parts: &mut Vec<Part>, part: Part) {
    if !parts.contains(&part) {
        parts.push(part);
    }
}

impl Part {
    fn of(part: EntryPart, has_code: bool) -> Self {
        match &part {
            EntryPart::Field(name) if has_code && is_part_of_code(name.expose()) => {
                Self::OneTimeCode
            }
            _ => Self::One(part),
        }
    }

    /// The place in a list. The rest stays as the core sorts it.
    fn place(&self) -> usize {
        let last = STANDARD_ORDER.len();
        match self {
            Self::One(EntryPart::Field(name)) => {
                let mut names = STANDARD_ORDER.iter();
                names
                    .position(|standard| *standard == name.expose())
                    .unwrap_or(last)
            }
            _ => last,
        }
    }

    /// Takes the part from an earlier version of an entry as an ordinary
    /// change. Returns whether something was changed.
    pub(crate) fn restore(
        &self,
        database: &mut Database,
        uuid: Uuid,
        index: usize,
        now: Time,
    ) -> Result<bool> {
        match self {
            Self::One(part) => edit::restore_part(database, uuid, index, part, now),
            Self::OneTimeCode => {
                let entry = database.entry(uuid);
                let earlier = entry.and_then(|entry| entry.earlier_versions().get(index));
                let Some((entry, earlier)) = entry.zip(earlier) else {
                    return Ok(false);
                };
                let is_meant = |field: &&Field| is_part_of_code(field.name.expose());
                let mut version = entry.current.copy()?;
                version.fields.retain(|field| !is_meant(&field));
                version
                    .fields
                    .extend(earlier.fields.iter().filter(is_meant).cloned());
                edit::change_entry(database, uuid, version, now)
            }
        }
    }
}

/// One part of an entry in two versions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ComparedPart {
    pub(crate) part: Part,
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
    let has_code = has_usable_code([earlier, current])?;
    let mut parts = Vec::new();
    for name in STANDARD_ORDER {
        let field = current.field(name).or_else(|| earlier.field(name));
        if let Some(field) = field {
            let is_empty = current.text(name).is_empty() && earlier.text(name).is_empty();
            if !is_empty {
                parts.push(Part::One(EntryPart::Field(field.name.clone())));
            }
        }
    }
    let fields = current.fields.iter().chain(&earlier.fields);
    for field in fields.filter(|field| !field_name::STANDARD.contains(&field.name.expose())) {
        add(
            &mut parts,
            Part::of(EntryPart::Field(field.name.clone()), has_code),
        );
    }
    for file in current.attachments.iter().chain(&earlier.attachments) {
        add(
            &mut parts,
            Part::One(EntryPart::Attachment(file.name.clone())),
        );
    }
    for part in &differences {
        add(&mut parts, part.clone());
    }
    let compared = parts.into_iter().map(|part| {
        Ok(ComparedPart {
            earlier: Content::of(earlier, &part)?,
            current: Content::of(current, &part)?,
            is_protected: is_protected(database, &part, [earlier, current]),
            differs: differences.contains(&part),
            is_single: part != Part::One(EntryPart::Unknown),
            part,
        })
    });
    compared.collect()
}

fn is_protected(database: &Database, part: &Part, versions: [&EntryVersion; 2]) -> bool {
    let Part::One(EntryPart::Field(name)) = part else {
        return false;
    };
    let name = name.expose();
    let mut fields = versions.iter().filter_map(|version| version.field(name));
    fields.any(|field| database.is_protected(field)) || totp::is_secret_field(name)
}

impl Content {
    fn of(version: &EntryVersion, part: &Part) -> Result<Self> {
        let some = |is_there: bool| {
            if is_there {
                Self::Something
            } else {
                Self::Missing
            }
        };
        let part = match part {
            Part::One(part) => part,
            // The key stays out of sight, as in the details: whoever sees it can
            // make the codes for ever.
            Part::OneTimeCode => return Ok(some(!totp::stored(version)?.is_empty())),
        };
        Ok(match part {
            EntryPart::Field(name) => {
                let field = version.field(name.expose());
                field.map_or(Self::Missing, |field| Self::Text(field.value.clone()))
            }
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
    use keemesh_core::{model::Value, totp::Setup};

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

    fn field(name: &str) -> Part {
        Part::One(EntryPart::Field(text(name)))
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
        let find = |part: &Part| parts.iter().find(|compared| compared.part == *part);
        let title = find(&field(field_name::TITLE)).unwrap();
        assert!(!title.differs && !title.is_protected);
        let password = find(&field(field_name::PASSWORD)).unwrap();
        assert!(password.differs && password.is_protected && password.is_single);
        assert_eq!(password.current, Content::Text(text("first")));
        assert_eq!(
            find(&Part::One(EntryPart::Icon)).unwrap().current,
            Content::Icon(5)
        );
        // Empty in both versions, or not different and nothing people look for.
        assert_eq!(find(&field(field_name::URL)), None);
        assert_eq!(find(&Part::One(EntryPart::Tags)), None);
    }

    #[test]
    fn a_one_time_code_is_one_part_and_comes_back_as_a_whole() {
        let store: fn(&mut EntryVersion) = |version| {
            let setup = Setup::from_key("JBSWY3DPEHPK3PXP").unwrap();
            totp::store(version, &setup).unwrap();
        };
        let (mut database, uuid) = changed(&[store, |version| {
            let setup = Setup::from_key("GEZDGNBVGY3TQOJQ").unwrap();
            totp::store(version, &setup).unwrap();
        }]);
        let entry = database.entry(uuid).unwrap();
        assert_eq!(versions(entry).unwrap()[0].changes, [Part::OneTimeCode]);
        let before = entry.earlier_versions()[1].clone();
        let parts = compare(&database, &before, &entry.current).unwrap();
        let code = parts.last().unwrap();
        assert_eq!(
            (&code.part, &code.current),
            (&Part::OneTimeCode, &Content::Something)
        );
        assert!(code.differs && code.is_single);
        assert_eq!(parts.len(), 2);

        let time = Time::from_seconds(2_000);
        assert!(
            Part::OneTimeCode
                .restore(&mut database, uuid, 1, time)
                .unwrap()
        );
        let entry = database.entry(uuid).unwrap();
        assert_eq!(totp::stored(&entry.current), totp::stored(&before));
        assert_eq!(entry.earlier_versions().len(), 3);
        assert!(
            !Part::OneTimeCode
                .restore(&mut database, uuid, 1, time)
                .unwrap()
        );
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
