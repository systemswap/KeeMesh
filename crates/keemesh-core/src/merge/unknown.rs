//! Which side counts for what this program does not know, at a place that both
//! versions of the database have (KDBX-05).

use super::side::{Both, Side};

/// Whose element counts if both sides have a different one with the same name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Priority {
    /// The one of this side, because its settings are newer.
    Side(Side),
    /// The one with the greater checksum, because the sides are equally new.
    Checksum,
}

impl Priority {
    pub(super) fn choose<T: Ord>(self, values: &Both<T>) -> Side {
        match self {
            Priority::Side(side) => side,
            Priority::Checksum => values.greater(),
        }
    }
}
