//! A database whose file is of version 3 (KDBX-02).
//!
//! This program writes version 4, which very old programs cannot open. So the file
//! stays as it is until the user has agreed to that. Until then no way leads to the
//! file: [`StoredFile`](crate::storage::StoredFile) itself refuses every write.
//!
//! There are two ways to get here. The database is opened from such a file: then it
//! can only be looked at. Or another program puts such a file in the place of an open
//! one (DB-09): then the user may be in the middle of a change. What the file has
//! comes into memory, changes go on there, and nothing is written until they have
//! answered.

use super::Session;
use crate::{rescue::Rescued, storage::Journal};

/// Why a database can only be looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadOnly {
    /// The file is of version 3.1 and does not prove that its header is unchanged. If
    /// somebody has changed it, the passwords are wrong now, and a save would make that
    /// permanent. There is no way out.
    UnprovenHeader,
    /// The file is of version 3, and the user has not agreed to convert it.
    /// [`Session::allow_conversion`] is the way out.
    OldFormat,
}

/// What the user has said about a file of version 3, as long as it must not be
/// converted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conversion {
    /// Nothing yet. They have to be asked as soon as they can answer.
    Open,
    /// No. They can change their mind, and are not asked again before the next
    /// unlocking.
    Refused,
}

/// What a session knows of the consent of the user. It counts only while
/// [`Journal::needs_consent`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Consent {
    /// The database was opened from a file of version 3.
    #[default]
    Missing,
    /// Such a file has come while the database was open.
    Awaited,
    Refused,
}

impl Session {
    /// Whether the database is open but can only be looked at, and why.
    ///
    /// While the answer about a file that [another program has put
    /// there](Session::conversion) is open, this is `None`: what the user has begun
    /// can be finished. Nothing of it reaches the file.
    #[must_use]
    pub fn read_only(&self) -> Option<ReadOnly> {
        let open = self.visible()?;
        if !open.content.settings.is_header_proven() {
            Some(ReadOnly::UnprovenHeader)
        } else if self.needs_consent() && self.consent != Consent::Awaited {
            Some(ReadOnly::OldFormat)
        } else {
            None
        }
    }

    /// Whether the database is open but can only be looked at, see
    /// [`Session::read_only`].
    #[must_use]
    pub fn is_read_only(&self) -> bool {
        self.read_only().is_some()
    }

    /// Whether the file of the open database is one of version 3 that must not be
    /// converted, and what the user has said about it. `None` if there is nothing to
    /// ask: the file is of version 4, the user has agreed, or it must not be converted
    /// at all because its [header is not proven](ReadOnly::UnprovenHeader).
    #[must_use]
    pub fn conversion(&self) -> Option<Conversion> {
        let open = self.visible()?;
        let is_possible = open.content.settings.is_header_proven() && self.needs_consent();
        is_possible.then_some(match self.consent {
            Consent::Missing | Consent::Awaited => Conversion::Open,
            Consent::Refused => Conversion::Refused,
        })
    }

    /// The user has agreed that the file becomes one of version 4, now or some time
    /// before: [`crate::config::Config::allows_conversion`] remembers it. To be called
    /// after every [`Session::unlocked`] in that case.
    ///
    /// Nothing is written by that. The next save writes version 4, also if it has begun
    /// already. It counts until the database is locked, for every file of version 3 that
    /// comes to its place.
    pub fn allow_conversion(&mut self) {
        if let Some(journal) = self.journal.as_ref().filter(|_| self.open.is_some()) {
            journal.allow_conversion();
        }
    }

    /// The user does not want another version of the format. The database can only be
    /// looked at from now on, until it is unlocked the next time or
    /// [`Session::allow_conversion`] comes after all.
    ///
    /// Changes that the file does not have stay in memory. If there are any
    /// ([`Session::is_settled`]), they have to be rescued now, see
    /// [`Session::note_rescued`]: they will not reach the file.
    pub fn refuse_conversion(&mut self) {
        self.consent = Consent::Refused;
    }

    /// The changes that the file does not have are in a rescued copy. As long as they
    /// cannot be saved and no others come, the database can be locked like a saved one.
    ///
    /// Returns `false` if the copy lacks something by now, or if it is one of another
    /// database.
    pub fn note_rescued(&mut self, rescued: &Rescued) -> bool {
        let is_it = self.is_own(&rescued.file) && rescued.revision == self.revision;
        if is_it {
            self.rescued = Some(rescued.revision);
        }
        is_it
    }

    /// Whether nothing is lost when the database is locked: its file has every change,
    /// or [a rescued copy](Session::note_rescued) has it, because the file must not be
    /// written.
    #[must_use]
    pub fn is_settled(&self) -> bool {
        self.is_saved() || (self.needs_consent() && self.rescued == Some(self.revision))
    }

    pub(super) fn needs_consent(&self) -> bool {
        self.open.is_some() && self.journal.as_ref().is_some_and(Journal::needs_consent)
    }
}
