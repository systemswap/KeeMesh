//! The errors of the application logic.

use std::io;

/// The result of the application logic.
pub type Result<T, E = Error> = core::result::Result<T, E>;

/// An error of the application logic. The user interface turns it into a text
/// (ARC-06). It never contains a secret.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// The core refuses the file, the key or the change.
    Core(keemesh_core::Error),
    /// A file cannot be read.
    Read(io::ErrorKind),
    /// A file cannot be written. The old file is untouched.
    Write(io::ErrorKind),
    /// The database is locked.
    Locked,
    /// There are changes that are not saved yet.
    NotSaved,
}

impl From<keemesh_core::Error> for Error {
    fn from(error: keemesh_core::Error) -> Self {
        Self::Core(error)
    }
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for Error {}
