//! What the setup of the targets in a network has in common.

use core::fmt;
use std::time::Duration;

/// How long a server may take (SYNC-05). There is no limit for the whole of a
/// call: a large file through a slow connection takes as long as it takes.
///
/// The usual values are made for a server that sleeps: it can need many seconds
/// until its disks turn, and the answer to the first request comes only then. The
/// user can cancel at any time, and nothing else waits for a sync.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Patience {
    /// The time until there is a connection.
    pub connect: Duration,
    /// The time in which nothing at all arrives or can be sent.
    pub silence: Duration,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(25),
            silence: Duration::from_secs(60),
        }
    }
}

/// Why a target cannot be made from what the user has entered. The user interface
/// translates the [`code`](SetupProblem::code) (ARC-06).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SetupProblem {
    /// There is no address.
    NoAddress,
    /// The addresses are not those of the same file: the names differ.
    DifferentFiles,
    /// Some addresses are encrypted and others are not. Whoever blocks the
    /// encrypted ones on the way would be told the password through another one.
    MixedEncryption,
    /// A certificate was confirmed for an address without encryption. Whoever
    /// has done that believes that the connection is safe.
    CertificateWithoutEncryption,
}

impl SetupProblem {
    /// A stable name for the user interface to translate.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::NoAddress => "setup-no-address",
            Self::DifferentFiles => "setup-different-files",
            Self::MixedEncryption => "setup-mixed-encryption",
            Self::CertificateWithoutEncryption => "setup-certificate-without-encryption",
        }
    }
}

impl fmt::Display for SetupProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for SetupProblem {}

/// The name of the file, given its name at every address (NET-03).
///
/// # Errors
///
/// [`SetupProblem::NoAddress`] and [`SetupProblem::DifferentFiles`].
pub(crate) fn common_name<N: PartialEq>(
    names: impl IntoIterator<Item = N>,
) -> Result<N, SetupProblem> {
    let mut names = names.into_iter();
    let name = names.next().ok_or(SetupProblem::NoAddress)?;
    if names.all(|other| other == name) {
        Ok(name)
    } else {
        Err(SetupProblem::DifferentFiles)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_addresses_have_the_same_file() {
        for (names, expected) in [
            (&["a"][..], Ok("a")),
            (&["a", "a", "a"], Ok("a")),
            (&[], Err(SetupProblem::NoAddress)),
            (&["a", "b"], Err(SetupProblem::DifferentFiles)),
            (&["a", "a", "A"], Err(SetupProblem::DifferentFiles)),
        ] {
            assert_eq!(common_name(names.iter().copied()), expected);
        }
    }

    #[test]
    fn every_problem_has_its_own_code() {
        let all = [
            SetupProblem::NoAddress,
            SetupProblem::DifferentFiles,
            SetupProblem::MixedEncryption,
            SetupProblem::CertificateWithoutEncryption,
        ];
        let codes: std::collections::BTreeSet<_> = all.iter().map(|it| it.code()).collect();
        assert_eq!(codes.len(), all.len());
        assert!(all.iter().all(|it| it.to_string() == it.code()));
    }
}
