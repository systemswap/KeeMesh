//! What can go wrong at a target.

use core::{fmt, time::Duration};

/// Why a call to a target has failed.
///
/// Every value has a stable [`code`](TargetError::code) that the user interface
/// translates (ARC-06). None of them carries an address, a name or a text of a
/// library (SEC-43).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TargetError {
    /// There is no connection, or it ended before a request that changes
    /// something was sent.
    NotReachable,
    /// The target has too much to do, or the file is locked for a moment. Nothing
    /// was done. It works again later, after the time that the target has named,
    /// or zero if it has named none (NET-18).
    Busy(Duration),
    /// The target refuses the name or the password. This must not be tried
    /// again without the user: servers block devices after a few times
    /// (NET-24).
    SignInRefused,
    /// The certificate of the server is not the one that the user has
    /// confirmed, or it cannot be checked (NET-13b, NET-14).
    Certificate,
    /// The server offers only a connection with less protection than the user has
    /// allowed: an old version of the protocol, messages that are not signed
    /// (NET-20, NET-21), or a login that everybody on the way can read (NET-11).
    Unprotected,
    /// The target does not allow this to the user.
    NotAllowed,
    /// There is no space left.
    Full,
    /// There is no such file.
    Missing,
    /// There is no such folder.
    NoFolder,
    /// The condition of a write or a renaming does not hold: another device was
    /// faster. Nothing was written.
    Changed,
    /// The target does not rename files, or not to a name that another file has.
    /// Both files are as before. What remains is to overwrite the database directly,
    /// if the user agrees (SYNC-26b).
    CannotRename,
    /// The file is larger than allowed (KDBX-07).
    TooLarge,
    /// The user has cancelled, and nothing was sent that changes something.
    Cancelled,
    /// A request that changes something was sent, and nobody knows whether it
    /// was carried out or still will be (SYNC-29b).
    Unknown,
    /// The target gave an answer that makes no sense, or refuses for another
    /// reason. It has changed nothing.
    Refused,
}

impl TargetError {
    /// Every value, those with a time without one.
    pub const ALL: [Self; 15] = [
        Self::NotReachable,
        Self::Busy(Duration::ZERO),
        Self::SignInRefused,
        Self::Certificate,
        Self::Unprotected,
        Self::NotAllowed,
        Self::Full,
        Self::Missing,
        Self::NoFolder,
        Self::Changed,
        Self::CannotRename,
        Self::TooLarge,
        Self::Cancelled,
        Self::Unknown,
        Self::Refused,
    ];

    /// A stable name for the user interface to translate. It does not change
    /// when the variants of the enumeration do.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::NotReachable => "target-not-reachable",
            Self::Busy(_) => "target-busy",
            Self::SignInRefused => "target-sign-in-refused",
            Self::Certificate => "target-certificate",
            Self::Unprotected => "target-unprotected",
            Self::NotAllowed => "target-not-allowed",
            Self::Full => "target-full",
            Self::Missing => "target-missing",
            Self::NoFolder => "target-no-folder",
            Self::Changed => "target-changed",
            Self::CannotRename => "target-cannot-rename",
            Self::TooLarge => "target-too-large",
            Self::Cancelled => "cancelled",
            Self::Unknown => "target-unknown-result",
            Self::Refused => "target-refused",
        }
    }
}

impl fmt::Display for TargetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for TargetError {}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn every_error_has_a_code_of_its_own() {
        let codes = TargetError::ALL.map(TargetError::code);
        assert_eq!(BTreeSet::from(codes).len(), TargetError::ALL.len());
        for code in codes {
            assert!(code.bytes().all(|c| c.is_ascii_lowercase() || c == b'-'));
        }
    }
}
