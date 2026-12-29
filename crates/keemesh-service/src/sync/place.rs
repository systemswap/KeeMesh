//! The look at a place before the user makes it a sync target (SYNC-32,
//! NET-30).

use std::{io, path::PathBuf};

use keemesh_core::kdbx::{Limits, LockedFile};
use keemesh_platform::files::{is_same_file, mount_point_of};

use super::TargetPlace;
use crate::{
    error::{Error, Result},
    storage::{StoredFile, check_folder_of, folder_of, follow_links},
};

/// What the user expects at the place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expected {
    /// A database that other devices may use already.
    Database,
    /// Nothing: the first sync creates the file.
    Nothing,
}

/// Looks whether a place can become a target of a database. Nothing is written,
/// and nothing is decided about the content: that takes the key, and the first
/// sync does it.
pub struct PlaceJob {
    /// The file in the file system that the user has chosen. For a server, see
    /// [`ServerSetup`](super::ServerSetup).
    pub path: PathBuf,
    /// What is to be there.
    pub expected: Expected,
    /// The working copy of the database. It is never its own target.
    pub working_copy: PathBuf,
}

impl std::fmt::Debug for PlaceJob {
    /// Without any name or path.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlaceJob").finish_non_exhaustive()
    }
}

/// A place that was looked at, for
/// [`Config::add_checked_target`](crate::config::Config::add_checked_target).
#[derive(Debug, Clone)]
pub struct CheckedPlace {
    pub(crate) place: TargetPlace,
    pub(crate) expected: Expected,
    pub(crate) mount_point: Option<PathBuf>,
    /// Whether the user has agreed that the file is overwritten directly
    /// (SYNC-26b).
    pub(crate) overwrites_directly: bool,
}

impl CheckedPlace {
    /// Where the file is or will be.
    #[must_use]
    pub fn place(&self) -> &TargetPlace {
        &self.place
    }
}

impl PlaceJob {
    /// Runs the job. A drive that does not answer keeps it waiting, so it needs a
    /// thread of its own.
    ///
    /// # Errors
    ///
    /// * [`Error::IsWorkingCopy`] if it is the working copy, also over a link,
    /// * the errors of the core and [`Error::Read`] if a database is expected and
    ///   there is none that can be read,
    /// * [`Error::Write`] with [`io::ErrorKind::AlreadyExists`] if there is a file
    ///   although none is expected, and with the error of the system if the
    ///   folder is not there.
    pub fn run(self) -> Result<CheckedPlace> {
        let path = &self.path;
        let of_folder = |error: io::Error| match self.expected {
            Expected::Database => Error::read(&error),
            Expected::Nothing => Error::write(&error),
        };
        check_folder_of(path).map_err(of_folder)?;
        if is_same_file(path, &self.working_copy).map_err(of_folder)? {
            return Err(Error::IsWorkingCopy);
        }
        match self.expected {
            Expected::Database => {
                let limits = Limits::DESKTOP;
                let read = StoredFile::read(path, limits.file_size);
                let (file, _) = read.map_err(|error| Error::read(&error))?;
                LockedFile::read(&file, &limits)?;
            }
            // Also a link that leads nowhere: somebody has put it there.
            Expected::Nothing if path.symlink_metadata().is_ok() => {
                return Err(Error::Write(io::ErrorKind::AlreadyExists));
            }
            Expected::Nothing => {}
        }
        let file = follow_links(path).map_err(of_folder)?;
        let mount_point = mount_point_of(folder_of(&file)).map_err(of_folder)?;
        Ok(CheckedPlace {
            place: TargetPlace::LocalPath(self.path),
            expected: self.expected,
            mount_point,
            overwrites_directly: false,
        })
    }
}
