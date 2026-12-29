//! A sync target of a database, as the user has set it up.

use std::path::{Path, PathBuf};

use keemesh_core::model::Uuid;
use keemesh_sync::{decide::Agreed, fingerprint::Known};

use super::ServerPlace;

/// Recognises a target on this device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TargetId(pub(crate) Uuid);

/// Where the file of a target is.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TargetPlace {
    /// A file in the file system (NET-30): in the folder of a sync client, on a
    /// USB stick or on a connected network drive. It need not exist yet.
    LocalPath(PathBuf),
    /// A file on a server. It need not exist yet either.
    Server(ServerPlace),
}

impl TargetPlace {
    /// The path, for a file in the file system.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::LocalPath(path) => Some(path),
            Self::Server(_) => None,
        }
    }

    /// The server, for a file on one.
    #[must_use]
    pub fn server(&self) -> Option<&ServerPlace> {
        match self {
            Self::LocalPath(_) => None,
            Self::Server(server) => Some(server),
        }
    }

    /// The place as it is shown to the user of this device.
    #[must_use]
    pub fn shown(&self) -> String {
        match self {
            Self::LocalPath(path) => path.to_string_lossy().into_owned(),
            Self::Server(server) => server.shown(),
        }
    }

    /// Whether both are certain to be the same file.
    #[must_use]
    pub fn is_same_file(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Server(one), Self::Server(other)) => one.is_same_file(other),
            _ => self == other,
        }
    }
}

/// A target with everything that a sync needs, from
/// [`crate::config::Config::sync_targets`].
#[derive(Debug, Clone)]
pub struct SyncTarget {
    pub(crate) id: TargetId,
    pub(crate) place: TargetPlace,
    /// What the user has agreed to for this sync. It comes with what is
    /// remembered for the target; answers to a question from the last sync are
    /// added here.
    pub agreed: Agreed,
    pub(crate) overwrites_directly: bool,
    /// Whether the server has refused the login at the last sync (NET-24).
    pub(crate) is_refused: bool,
    pub(crate) known: Known,
    /// Where the file system of the folder began, see `local_path`.
    pub(crate) mount_point: Option<PathBuf>,
}

impl SyncTarget {
    /// Which target it is.
    #[must_use]
    pub fn id(&self) -> TargetId {
        self.id
    }

    /// Where its file is.
    #[must_use]
    pub fn place(&self) -> &TargetPlace {
        &self.place
    }
}
