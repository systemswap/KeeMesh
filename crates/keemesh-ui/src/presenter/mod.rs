//! Turns the model of the core into rows and values, and what has been
//! entered back into versions of the model.
//!
//! Nothing here knows Slint, so everything can be tested without a window.
//! Texts that the user reads are not made here: the presenters supply codes
//! and values, the Slint files the sentences (I18N-04).

pub(crate) mod date;
pub(crate) mod details;
pub(crate) mod draft;
pub(crate) mod entries;
pub(crate) mod group_form;
pub(crate) mod groups;
pub(crate) mod history;
pub(crate) mod icon;
pub(crate) mod problem;
pub(crate) mod size;
pub(crate) mod strength;

use keemesh_core::{
    Result,
    model::{Database, Entry, Group, field_name},
    refs::{self, References},
};

/// The text of a field as it is meant: references to other entries are
/// replaced by what they refer to (KDBX-16).
///
/// A reference to something protected, for example to a password, stays as it
/// is: these texts are always visible (SEC-30).
///
/// A list uses the same `references` for all its rows. They remember what was
/// found.
pub(crate) fn shown_text<'a>(
    references: &mut References<'a>,
    entry: &'a Entry,
    field: &str,
) -> Result<String> {
    let text = entry.current.text(field);
    if refs::has_references(text) {
        let resolved = references.resolve_field(entry, field)?;
        if !resolved.is_protected {
            return Ok(resolved.text.expose().to_owned());
        }
    }
    Ok(text.to_owned())
}

/// The names of the groups from the topmost one, as one text.
pub(crate) fn path_text(groups: &[&Group]) -> String {
    let names: Vec<&str> = groups.iter().map(|group| group.name()).collect();
    names.join(" / ")
}

/// The groups from the topmost one to the one that contains `entry`.
pub(crate) fn path_to_entry(database: &Database, entry: keemesh_core::model::Uuid) -> Vec<&Group> {
    fn walk<'a>(
        group: &'a Group,
        entry: keemesh_core::model::Uuid,
        path: &mut Vec<&'a Group>,
    ) -> bool {
        path.push(group);
        let is_here = group.entries.iter().any(|member| member.uuid() == entry);
        if is_here || group.groups.iter().any(|group| walk(group, entry, path)) {
            return true;
        }
        path.pop();
        false
    }
    let mut path = Vec::new();
    walk(&database.root, entry, &mut path);
    path
}

/// The groups from the topmost one to `wanted` itself.
pub(crate) fn path_to_group(database: &Database, wanted: keemesh_core::model::Uuid) -> Vec<&Group> {
    fn walk<'a>(
        group: &'a Group,
        wanted: keemesh_core::model::Uuid,
        path: &mut Vec<&'a Group>,
    ) -> bool {
        path.push(group);
        if group.uuid == wanted || group.groups.iter().any(|group| walk(group, wanted, path)) {
            return true;
        }
        path.pop();
        false
    }
    let mut path = Vec::new();
    walk(&database.root, wanted, &mut path);
    path
}

/// The order in which texts are listed: upper case and lower case are the
/// same.
pub(crate) fn sort_key(text: &str) -> String {
    text.to_lowercase()
}

/// The standard fields in the order in which people know them.
pub(crate) const STANDARD_ORDER: [&str; 5] = [
    field_name::TITLE,
    field_name::USER_NAME,
    field_name::PASSWORD,
    field_name::URL,
    field_name::NOTES,
];
