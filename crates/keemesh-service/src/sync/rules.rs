//! Whether a target may be asked in the present network (SYNC-05).

use std::fmt;

use super::TargetPlace;

/// Decides whether a target may be asked now. The network is
/// looked at once for every sync, before anything goes to the target.
///
/// The user interface can give another answer for a sync that the user has
/// started after a question (SYNC-03).
pub trait NetworkRules: fmt::Debug + Send + Sync {
    /// Whether a sync may open a connection to this place. This can take a
    /// moment and runs in the thread of the sync.
    fn allows(&self, place: &TargetPlace) -> bool;
}

/// For a program without any rules: every target may be asked in every network.
/// A folder on this computer needs none (NET-31). A server is one that the user has
/// set up and that has to prove who it is, except over SMB (NET-22).
#[derive(Debug, Clone, Copy, Default)]
pub struct NoRules;

impl NetworkRules for NoRules {
    fn allows(&self, _: &TargetPlace) -> bool {
        true
    }
}
