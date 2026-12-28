//! The times of groups and entries.

use super::{Time, Unknown, Value};
use crate::error::Result;

/// The times of a group or an entry.
///
/// A time that is absent or unreadable is shown as such. It is never replaced
/// by the current time, because a merge would take that for a change.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Times {
    /// When the object was created.
    pub created: Value<Time>,
    /// When the object was changed.
    pub last_modified: Value<Time>,
    /// When the object was used. Programs do not agree about when to set it.
    pub last_accessed: Value<Time>,
    /// When the object expires, if [`Times::expires`] says that it does.
    pub expiry: Value<Time>,
    /// See [`Times::expires`].
    pub expires: Value<bool>,
    /// How often the object was used.
    pub usage_count: Value<u64>,
    /// When the object was moved to another place.
    pub location_changed: Value<Time>,
    /// What else the file contains here.
    pub unknown: Unknown,
}

impl Times {
    /// A copy that reports a lack of memory, unlike [`Clone::clone`].
    ///
    /// # Errors
    ///
    /// [`crate::Error::OutOfMemory`].
    pub fn copy(&self) -> Result<Self> {
        Ok(Self {
            unknown: self.unknown.copy()?,
            ..self.known()
        })
    }

    /// The times without what else the file contains here.
    pub(crate) fn known(&self) -> Self {
        Self {
            created: self.created.clone(),
            last_modified: self.last_modified.clone(),
            last_accessed: self.last_accessed.clone(),
            expiry: self.expiry.clone(),
            expires: self.expires.clone(),
            usage_count: self.usage_count.clone(),
            location_changed: self.location_changed.clone(),
            unknown: Unknown::default(),
        }
    }

    /// Whether the object expires at all.
    #[must_use]
    pub fn expires(&self) -> bool {
        self.expires.get_or(false)
    }

    /// Whether the object has expired at the time `now`: it expires, and the
    /// time for it has been reached. If that time is missing or cannot be read,
    /// it has not, as nobody knows when it would.
    #[must_use]
    pub fn has_expired(&self, now: Time) -> bool {
        self.expires() && self.expiry.get().is_some_and(|expiry| expiry <= now)
    }
}
