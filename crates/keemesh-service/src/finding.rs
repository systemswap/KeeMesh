//! What is in a file that the user does not see (KDBX-04).
//!
//! The core counts everything that is unusual in a file. Most of it is no reason to
//! speak to the user. Here is decided what is one, and what can be promised: not all of
//! it is in the file after the next save.

use keemesh_core::file::Remarks;
use serde_json::Value;

use crate::config::{Field, Object};

/// Something in a file of which the user should know.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Finding {
    /// What it is.
    pub kind: FindingKind,
    /// How often it is there. The user is not told once more of what has become less.
    count: u64,
}

/// What a [`Finding`] is. If there is more than one, the last of these counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindingKind {
    /// A newer version of the format has brought parts that this program does not know.
    /// They are kept and written back.
    Unknown,
    /// Values that cannot be read, attachments without their content, or groups and
    /// entries without the identifier that every one has.
    Damaged,
    /// Data to which nothing refers that this program knows. It is gone after the next
    /// save.
    Unplaced,
}

impl Finding {
    /// Looks through the remarks about a file. The number of a newer version alone is
    /// no finding: a file with nothing new in it is one like every other.
    #[must_use]
    pub fn of(remarks: &Remarks) -> Option<Self> {
        let (file, document) = (&remarks.file, &remarks.document);
        let is_newer = file.newer_version;
        // In a version that is known, other programs leave such contents behind. In a
        // newer one, a part that is unknown here can refer to them.
        let unused = document.unused_attachments * u64::from(is_newer);
        let unplaced = unused.saturating_add(file.trailing_data.into());
        let damaged = document
            .unreadable_values
            .saturating_add(document.attachments_without_content)
            .saturating_add(document.created_uuids);
        // In a version that is known, this is what other programs have added for
        // themselves.
        let unknown = document
            .unknown_content
            .saturating_add(file.unknown_parts.into());
        let unknown = unknown * u64::from(is_newer);
        let found = [
            (FindingKind::Unplaced, unplaced),
            (FindingKind::Damaged, damaged),
            (FindingKind::Unknown, unknown),
        ];
        let (kind, count) = found.into_iter().find(|(_, count)| *count > 0)?;
        Some(Self { kind, count })
    }

    /// Whether the user has to hear of this after they have heard of `told`.
    pub(crate) fn is_news_after(self, told: Option<Self>) -> bool {
        told.is_none_or(|told| told.kind != self.kind || told.count < self.count)
    }
}

impl FindingKind {
    const ALL: [Self; 3] = [Self::Unknown, Self::Damaged, Self::Unplaced];

    fn name(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Damaged => "damaged",
            Self::Unplaced => "unplaced",
        }
    }
}

impl Field for Finding {
    fn read(value: &Value) -> Option<Self> {
        let name = value.get("kind")?.as_str()?;
        let mut kinds = FindingKind::ALL.into_iter();
        Some(Self {
            kind: kinds.find(|kind| kind.name() == name)?,
            count: value.get("count")?.as_u64()?,
        })
    }

    fn write(&self) -> Value {
        Value::Object(Object::from_iter([
            ("kind".to_owned(), self.kind.name().into()),
            ("count".to_owned(), self.count.into()),
        ]))
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::config::Config;

    /// What is found in a file with one of these remarks.
    fn found(is_newer: bool, note: impl FnOnce(&mut Remarks)) -> Option<Finding> {
        let mut remarks = Remarks::default();
        remarks.file.newer_version = is_newer;
        note(&mut remarks);
        Finding::of(&remarks)
    }

    fn kind(is_newer: bool, note: impl FnOnce(&mut Remarks)) -> Option<FindingKind> {
        found(is_newer, note).map(|finding| finding.kind)
    }

    #[test]
    fn only_what_is_hidden_from_the_user_is_a_finding() {
        use FindingKind::{Damaged, Unknown, Unplaced};
        // A number alone is none.
        assert_eq!(kind(true, |_| ()), None);
        assert_eq!(kind(true, |it| it.file.unknown_parts = true), Some(Unknown));
        assert_eq!(
            kind(true, |it| it.document.unknown_content = 2),
            Some(Unknown)
        );
        assert_eq!(
            kind(true, |it| it.document.unused_attachments = 1),
            Some(Unplaced)
        );
        // In a version that is known, this is nothing new.
        assert_eq!(kind(false, |it| it.file.unknown_parts = true), None);
        assert_eq!(kind(false, |it| it.document.unknown_content = 2), None);
        assert_eq!(kind(false, |it| it.document.unused_attachments = 1), None);
        for is_newer in [false, true] {
            let kind = |note: fn(&mut Remarks)| kind(is_newer, note);
            assert_eq!(kind(|it| it.document.unreadable_values = 1), Some(Damaged));
            assert_eq!(
                kind(|it| it.document.attachments_without_content = 1),
                Some(Damaged)
            );
            assert_eq!(kind(|it| it.document.created_uuids = 1), Some(Damaged));
            assert_eq!(kind(|it| it.file.trailing_data = true), Some(Unplaced));
            // Of these, the user is told in another way or not at all.
            assert_eq!(kind(|it| it.document.similar_names = 1), None);
            assert_eq!(kind(|it| it.document.missing_icons = 1), None);
            assert_eq!(kind(|it| it.file.header_hash_missing = true), None);
        }
        // What is lost comes before what stays.
        let all = |it: &mut Remarks| {
            it.file.unknown_parts = true;
            it.document.unreadable_values = 1;
            it.file.trailing_data = true;
        };
        assert_eq!(kind(true, all), Some(Unplaced));
        let two = |it: &mut Remarks| {
            it.file.unknown_parts = true;
            it.document.unreadable_values = 1;
        };
        assert_eq!(kind(true, two), Some(Damaged));
    }

    #[test]
    fn a_finding_is_news_once() {
        let mut config = Config::default();
        let path = Path::new("/example/one.kdbx");
        let unreadable = |count| found(false, |it| it.document.unreadable_values = count);
        let unknown = found(true, |it| it.file.unknown_parts = true);
        for (finding, is_news) in [
            (None, false),
            (unreadable(2), true),
            (unreadable(2), false),
            // The user has set one of the values anew.
            (unreadable(1), false),
            (unreadable(2), true),
            (unknown, true),
            (unknown, false),
            // Another program has written the file without it, and then with it.
            (None, false),
            (unknown, true),
        ] {
            assert_eq!(config.note_finding(path, finding), is_news, "{finding:?}");
        }
        let other = Path::new("/example/two.kdbx");
        assert!(config.note_finding(other, unknown));
    }
}
