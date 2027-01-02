//! From the values of the presenters to the structures of the window.

use std::path::Path;

use keemesh_core::{edit::EntryPart, model::field_name};
use slint::SharedString;

use super::pictures::Pictures;
use crate::{
    generated::{self, PartKind, Strength, StrengthLevel},
    presenter::{
        shortened::{LINE, ROWS, beginning},
        strength::{self, Level},
        tree::{Kind, TreeRow},
        tree_lines,
    },
};

/// A number for the window. No list is so long that this matters.
pub(super) fn int(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

/// The place in a list that the window names. Negative numbers mean none.
pub(super) fn place(index: i32) -> Option<usize> {
    usize::try_from(index).ok()
}

/// The place in a list for the window.
pub(super) fn index(place: Option<usize>) -> i32 {
    place.map_or(-1, int)
}

/// The name of a file as it is shown.
pub(super) fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

pub(super) fn strength(strength: strength::Strength) -> Strength {
    Strength {
        bits: i32::try_from(strength.bits).unwrap_or(i32::MAX),
        level: match strength.level {
            Level::VeryWeak => StrengthLevel::VeryWeak,
            Level::Weak => StrengthLevel::Weak,
            Level::Fair => StrengthLevel::Fair,
            Level::Good => StrengthLevel::Good,
            Level::VeryGood => StrengthLevel::VeryGood,
        },
    }
}

/// The kind of a field for its name on the screen.
pub(super) fn field_kind(name: &str) -> PartKind {
    match name {
        field_name::TITLE => PartKind::Title,
        field_name::USER_NAME => PartKind::UserName,
        field_name::PASSWORD => PartKind::Password,
        field_name::URL => PartKind::Address,
        field_name::NOTES => PartKind::Notes,
        _ => PartKind::Field,
    }
}

/// A text that stands in one line, as the window gets it.
pub(super) fn line(text: &str) -> SharedString {
    beginning(text, LINE).as_ref().into()
}

/// The first rows of a list of which the window draws all, with one more at the end if
/// there are more than [`ROWS`] in the database.
pub(super) fn with_rest<T>(mut rows: Vec<T>, count: usize, rest: impl FnOnce() -> T) -> Vec<T> {
    if count > ROWS {
        rows.push(rest());
    }
    rows
}

/// The kind of a part and its own name, if it has one.
pub(super) fn part_kind(part: &EntryPart) -> (PartKind, &str) {
    match part {
        EntryPart::Field(name) => (field_kind(name.expose()), name.expose()),
        EntryPart::OneTimeCode => (PartKind::OneTimeCode, ""),
        EntryPart::Attachment(name) => (PartKind::Attachment, name.expose()),
        EntryPart::Tags => (PartKind::Tags, ""),
        EntryPart::Icon => (PartKind::Icon, ""),
        EntryPart::Foreground => (PartKind::Foreground, ""),
        EntryPart::Background => (PartKind::Background, ""),
        EntryPart::OverrideUrl => (PartKind::OverrideAddress, ""),
        EntryPart::QualityCheck => (PartKind::QualityCheck, ""),
        EntryPart::Expiry => (PartKind::Expiry, ""),
        EntryPart::AutoType => (PartKind::AutoType, ""),
        EntryPart::CustomData => (PartKind::PluginData, ""),
        EntryPart::Unknown => (PartKind::Unknown, ""),
    }
}

/// A row of the tree as the window draws it.
pub(super) fn tree_row(row: &TreeRow, pictures: &Pictures) -> generated::TreeRow {
    let lines = tree_lines::lines(row);
    let common = generated::TreeRow {
        level: int(row.level),
        title: row.title.as_str().into(),
        icon: pictures.icon(row.icon),
        expired: row.is_expired,
        lines: int(lines.passing),
        begins_line: lines.has_beginning,
        ..generated::TreeRow::default()
    };
    match &row.kind {
        Kind::Group {
            count,
            is_expandable,
            is_expanded,
        } => generated::TreeRow {
            count: int(*count),
            expandable: *is_expandable,
            expanded: *is_expanded,
            ..common
        },
        Kind::Entry {
            user_name,
            has_attachments,
        } => generated::TreeRow {
            entry: true,
            subtitle: user_name.as_str().into(),
            attached: *has_attachments,
            ..common
        },
    }
}
