//! An estimate of the memory that the content of a database needs.
//!
//! An empty element takes a few bytes in a document and hundreds in memory.
//! A small file could therefore ask for all memory there is, and the limits
//! for the size of the document do not help (KDBX-07). The reader adds up
//! what every part will take and stops at a limit. The writer adds up the
//! same numbers, so that it never writes a file that the reader refuses.

use crate::{
    error::Result,
    kdbx::{Attachment, LimitKind, check},
    model::{
        Association, AttachedFile, Attribute, CustomDataItem, CustomIcon, DeletedObject, Entry,
        EntryVersion, Field, Group, Part,
    },
};

/// What an element of a list costs. A list that is still growing has up to
/// twice the size it needs; it is cut to its size when it is complete.
const fn listed<T>() -> u64 {
    2 * size_of::<T>() as u64
}

/// What a piece of unknown content costs. Most objects have none, so the
/// first piece also pays for the place where they are kept.
const fn unknown<T>() -> u64 {
    4 * size_of::<T>() as u64 + 160
}

/// What a text costs besides its characters: two counters, the address and
/// the lengths of the text, and the overhead of two allocations.
const TEXT: u64 = 80;

pub(super) const GROUP: u64 = listed::<Group>();
pub(super) const ENTRY: u64 = listed::<Entry>();
pub(super) const VERSION: u64 = listed::<EntryVersion>();
pub(super) const FIELD: u64 = listed::<Field>();
pub(super) const ATTACHED_FILE: u64 = listed::<AttachedFile>();
pub(super) const ASSOCIATION: u64 = listed::<Association>();
pub(super) const ITEM: u64 = listed::<CustomDataItem>();
pub(super) const ICON: u64 = listed::<CustomIcon>();
pub(super) const DELETED_OBJECT: u64 = listed::<DeletedObject>();
/// A content of an attachment that stands in the document: two counters and
/// the address of the content, and its place in the tables by which it is
/// found.
pub(super) const CONTENT: u64 = 4 * size_of::<(u64, Attachment)>() as u64 + 160;
pub(super) const ATTRIBUTE: u64 = unknown::<Attribute>();
pub(super) const PART: u64 = unknown::<Part>();

/// The weight of a text. The empty one takes no memory of its own.
pub(super) fn text(text: &str) -> u64 {
    bytes(text.as_bytes())
}

/// The weight of a value on the heap.
pub(super) fn bytes(bytes: &[u8]) -> u64 {
    match u64::try_from(bytes.len()) {
        Ok(0) => 0,
        Ok(len) => len.saturating_add(TEXT),
        Err(_) => u64::MAX,
    }
}

/// The sum so far and the largest one allowed.
#[derive(Debug)]
pub(super) struct Budget {
    used: u64,
    maximum: u64,
}

impl Budget {
    pub(super) fn new(maximum: u64) -> Self {
        Self { used: 0, maximum }
    }

    /// Adds a part.
    ///
    /// # Errors
    ///
    /// [`crate::Error::LimitExceeded`] if the sum is too large now.
    pub(super) fn charge(&mut self, weight: u64) -> Result<()> {
        self.used = self.used.saturating_add(weight);
        check(LimitKind::Content, self.used, self.maximum)
    }

    pub(super) fn used(&self) -> u64 {
        self.used
    }
}
