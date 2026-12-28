//! What the main view shows of the selected entry (UI-50).

use std::collections::BTreeSet;

use keemesh_core::{
    Error, Result,
    model::{Database, Entry, Field, Time, Uuid, field_name},
    refs::{self, References},
    secret::SharedText,
    totp::{self, Setup},
};

use super::{STANDARD_ORDER, icon::IconRef, path_text, path_to_entry, shown_text};

/// The details of an entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Details {
    pub(crate) entry: Uuid,
    pub(crate) title: String,
    pub(crate) path: String,
    pub(crate) icon: IconRef,
    pub(crate) fields: Vec<ShownField>,
    /// Empty if they are protected; they are one of the fields then.
    pub(crate) notes: String,
    pub(crate) tags: Vec<String>,
    /// Names and sizes in bytes.
    pub(crate) attachments: Vec<(String, usize)>,
    pub(crate) codes: Vec<OneTimeCode>,
    pub(crate) created: Option<Time>,
    pub(crate) modified: Option<Time>,
    /// Only if the entry expires.
    pub(crate) expiry: Option<Time>,
    pub(crate) is_expired: bool,
    pub(crate) earlier_versions: usize,
    pub(crate) is_merged: bool,
}

/// A field as it is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShownField {
    pub(crate) name: SharedText,
    /// References to other entries are replaced.
    pub(crate) value: SharedText,
    pub(crate) is_protected: bool,
    /// A reference leads nowhere.
    pub(crate) is_unresolved: bool,
}

/// A one-time code of the entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OneTimeCode {
    Usable(Setup),
    /// The code of the error.
    Unusable(&'static str),
}

impl Details {
    pub(crate) fn of(database: &Database, entry: &Entry, now: Time) -> Result<Self> {
        let version = &entry.current;
        let codes = codes(entry)?;
        let mut each = codes.iter();
        let are_codes_usable =
            !codes.is_empty() && each.all(|code| matches!(code, OneTimeCode::Usable(_)));

        let mut references = References::new(database);
        let mut fields = Vec::new();
        for name in STANDARD_ORDER {
            if let Some(field) = version.field(name) {
                let is_elsewhere = name == field_name::TITLE
                    || (name == field_name::NOTES && !database.is_protected(field));
                if !is_elsewhere && !field.value.is_empty() {
                    fields.push(ShownField::of(database, &mut references, entry, field)?);
                }
            }
        }
        for field in own_fields(entry) {
            // The key of a code that is shown stays out of sight: whoever sees
            // it can make the codes for ever.
            if !(are_codes_usable && is_part_of_code(field.name.expose())) {
                fields.push(ShownField::of(database, &mut references, entry, field)?);
            }
        }

        let notes = version.field(field_name::NOTES);
        let notes = notes.filter(|field| !database.is_protected(field));
        let times = version.times.as_ref();
        let expiry = times
            .filter(|times| times.expires())
            .and_then(|times| times.expiry.get());
        Ok(Self {
            entry: entry.uuid(),
            title: shown_text(&mut references, entry, field_name::TITLE)?,
            path: path_text(&path_to_entry(database, entry.uuid())),
            icon: IconRef::of_version(version),
            fields,
            notes: match notes {
                Some(_) => shown_text(&mut references, entry, field_name::NOTES)?,
                None => String::new(),
            },
            tags: version.tags()?.into_iter().map(str::to_owned).collect(),
            attachments: version
                .attachments
                .iter()
                .map(|file| (file.name.expose().to_owned(), file.content.data().len()))
                .collect(),
            codes,
            created: times.and_then(|times| times.created.get()),
            modified: times.and_then(|times| times.last_modified.get()),
            expiry,
            is_expired: times.is_some_and(|times| times.has_expired(now)),
            earlier_versions: entry.earlier_versions().len(),
            is_merged: false,
        })
    }
}

impl ShownField {
    fn of<'a>(
        database: &Database,
        references: &mut References<'a>,
        entry: &'a Entry,
        field: &Field,
    ) -> Result<Self> {
        let is_key = totp::is_secret_field(field.name.expose());
        let mut shown = Self {
            name: field.name.clone(),
            value: field.value.clone(),
            is_protected: database.is_protected(field) || is_key,
            is_unresolved: false,
        };
        if refs::has_references(field.value.expose()) {
            let resolved = references.resolve_field(entry, field.name.expose())?;
            shown.value = SharedText::copy_of(resolved.text.expose())?;
            // The text of a protected field stays protected at a second place.
            shown.is_protected |= resolved.is_protected;
            shown.is_unresolved = !resolved.unresolved.is_empty();
        }
        Ok(shown)
    }
}

/// The fields that a user has added, in the order of the file.
pub(crate) fn own_fields(entry: &Entry) -> impl Iterator<Item = &Field> {
    let is_own = |field: &&Field| !field_name::STANDARD.contains(&field.name.expose());
    entry.current.fields.iter().filter(is_own)
}

/// Whether a field with this name belongs to the setup of a one-time code that
/// depends on the time.
pub(crate) fn is_part_of_code(name: &str) -> bool {
    let is_for_counter = name.starts_with("HmacOtp-");
    name.starts_with("TimeOtp-")
        || name == "TOTP Settings"
        || (totp::is_secret_field(name) && !is_for_counter)
}

/// The one-time codes of an entry. If the programs that have written them
/// agree, that is one, otherwise all of them.
fn codes(entry: &Entry) -> Result<Vec<OneTimeCode>> {
    let mut stored = totp::stored(&entry.current)?;
    if totp::agree(&stored) {
        stored.truncate(1);
    }
    let codes = stored.into_iter().map(|stored| match stored.setup {
        Ok(setup) => OneTimeCode::Usable(setup),
        Err(problem) => OneTimeCode::Unusable(Error::OneTimeCode(problem).code()),
    });
    Ok(codes.collect())
}

/// The fields whose value is shown because the user has asked for it. It
/// starts empty for every entry (SEC-30).
pub(crate) type Revealed = BTreeSet<usize>;

#[cfg(test)]
mod tests {
    use keemesh_core::{edit, model::EntryVersion};

    use super::*;

    fn text(text: &str) -> SharedText {
        SharedText::copy_of(text).unwrap()
    }

    fn details(change: impl FnOnce(&mut EntryVersion)) -> Details {
        let now = Time::from_seconds(5_000);
        let mut database = edit::new_database("Example", "Example", now).unwrap();
        let mut version = edit::new_entry(&database).unwrap();
        change(&mut version);
        let root = database.root.uuid;
        let entry = edit::add_entry(&mut database, root, version, now).unwrap();
        Details::of(&database, database.entry(entry).unwrap(), now).unwrap()
    }

    fn names(details: &Details) -> Vec<&str> {
        details
            .fields
            .iter()
            .map(|field| field.name.expose())
            .collect()
    }

    #[test]
    fn the_password_is_protected_and_empty_fields_are_left_out() {
        let details = details(|version| {
            version.set_field(field_name::TITLE, text("Example"), false);
            version.set_field(field_name::PASSWORD, text("invented"), true);
            version.set_field(field_name::NOTES, text("a note"), false);
            version.set_field("Customer number", text("12"), false);
        });
        assert_eq!(names(&details), [field_name::PASSWORD, "Customer number"]);
        assert!(details.fields[0].is_protected);
        assert!(!details.fields[1].is_protected);
        assert_eq!(
            (details.title.as_str(), details.notes.as_str()),
            ("Example", "a note")
        );
        assert_eq!(details.path, "Example");
    }

    #[test]
    fn a_reference_to_a_password_does_not_show_it() {
        let details = details(|version| {
            version.set_field(field_name::PASSWORD, text("invented"), true);
            version.set_field(field_name::USER_NAME, text("somebody"), false);
            version.set_field(field_name::TITLE, text("{REF:P@U:somebody}"), false);
            version.set_field(field_name::NOTES, text("{REF:U@U:somebody}"), false);
            version.set_field("Copy", text("{REF:P@U:somebody}"), false);
        });
        assert_eq!(details.title, "{REF:P@U:somebody}");
        assert_eq!(details.notes, "somebody");
        // A field can be hidden, so it has the value.
        let copy = details.fields.last().unwrap();
        assert_eq!((copy.value.expose(), copy.is_protected), ("invented", true));
    }

    #[test]
    fn the_key_of_a_usable_code_is_not_among_the_fields() {
        let usable = details(|version| {
            let setup = Setup::from_key("JBSWY3DPEHPK3PXP").unwrap();
            totp::store(version, &setup).unwrap();
        });
        assert_eq!(names(&usable), Vec::<&str>::new());
        assert!(matches!(usable.codes[..], [OneTimeCode::Usable(_)]));
    }

    #[test]
    fn a_code_that_cannot_be_used_is_said_and_its_key_can_be_seen() {
        let unusable = details(|version| version.set_field("otp", text("otpauth://x"), false));
        assert_eq!(names(&unusable), ["otp"]);
        // Another program may not have marked the key.
        assert!(unusable.fields[0].is_protected);
        assert!(matches!(unusable.codes[..], [OneTimeCode::Unusable(_)]));
    }

    #[test]
    fn an_expiry_that_is_switched_off_is_not_shown() {
        let of = |expires| {
            details(|version| {
                let times = version.times.get_or_insert_default();
                times.expiry = keemesh_core::model::Value::Known(Time::from_seconds(10));
                times.expires = keemesh_core::model::Value::Known(expires);
            })
        };
        assert_eq!((of(false).expiry, of(false).is_expired), (None, false));
        assert_eq!(
            (of(true).expiry, of(true).is_expired),
            (Some(Time::from_seconds(10)), true)
        );
    }
}
