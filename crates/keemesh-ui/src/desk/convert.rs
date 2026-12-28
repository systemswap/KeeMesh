//! From the values of the presenters to the structures of the window.

use std::{cell::RefCell, collections::HashMap, path::Path};

use keemesh_core::{
    edit::EntryPart,
    icon::Picture,
    model::{Database, Uuid, field_name},
};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

use crate::{
    generated::{self, ObjectIcon, PartKind, Strength, StrengthLevel},
    presenter::{
        history::Part,
        icon::IconRef,
        strength::{self, Level},
        tree::{Kind, TreeRow},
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

/// The kind of a part and its own name, if it has one.
pub(super) fn part_kind(part: &Part) -> (PartKind, &str) {
    let part = match part {
        Part::One(part) => part,
        Part::OneTimeCode => return (PartKind::OneTimeCode, ""),
    };
    match part {
        EntryPart::Field(name) => (field_kind(name.expose()), name.expose()),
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
pub(super) fn tree_row(
    row: &TreeRow,
    database: &Database,
    pictures: &Pictures,
) -> generated::TreeRow {
    let common = generated::TreeRow {
        level: int(row.level),
        title: row.title.as_str().into(),
        icon: pictures.icon(row.icon, database),
        expired: row.is_expired,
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
        Kind::Entry { user_name } => generated::TreeRow {
            entry: true,
            subtitle: user_name.as_str().into(),
            ..common
        },
    }
}

/// The pictures of a database. A picture is decoded once, and only when it is
/// shown.
#[derive(Default)]
pub(super) struct Pictures(RefCell<HashMap<Uuid, Option<Image>>>);

impl Pictures {
    /// The icon as the window draws it. If the picture cannot be used, that is
    /// the built-in one.
    pub(super) fn icon(&self, icon: IconRef, database: &Database) -> ObjectIcon {
        let picture = icon.custom.and_then(|uuid| self.picture(uuid, database));
        ObjectIcon {
            number: i32::try_from(icon.number).unwrap_or(0),
            has_picture: picture.is_some(),
            picture: picture.unwrap_or_default(),
        }
    }

    fn picture(&self, uuid: Uuid, database: &Database) -> Option<Image> {
        let mut pictures = self.0.borrow_mut();
        pictures
            .entry(uuid)
            .or_insert_with(|| decode(uuid, database))
            .clone()
    }
}

fn decode(uuid: Uuid, database: &Database) -> Option<Image> {
    let icon = database.meta.custom_icon(uuid)?;
    let picture = Picture::decode(icon.data.known()?.expose()).ok()?;
    let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(picture.width(), picture.height());
    let target = pixels.make_mut_bytes();
    // Both have four bytes for each pixel.
    if target.len() != picture.rgba().len() {
        return None;
    }
    target.copy_from_slice(picture.rgba());
    Some(Image::from_rgba8(pixels))
}
