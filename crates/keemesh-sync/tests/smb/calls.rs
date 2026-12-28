//! All calls of a target, so that a test can go through them.

use keemesh_sync::{
    smb::Smb,
    target::{Condition, Existing, Folder, Place, Result, Target},
};
use smb2::types::Command;

use crate::{
    disk::Disk,
    server::{NAME, path},
    support::control::User,
};

pub(crate) const OLD: &[u8] = b"the version that is there";
pub(crate) const NEW: &[u8] = b"the version that takes its place, and it is longer";

/// The largest file that is loaded.
pub(crate) const LIMIT: u64 = 1 << 20;

const PREPARED: Place<'_> = Place::Beside("prepared.new");
const OTHER: Place<'_> = Place::Beside("other.new");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Call {
    Look,
    Load,
    List,
    Create,
    Replace,
    Rename,
    Delete,
    Overwrite,
}

pub(crate) const ALL: [Call; 8] = [
    Call::Look,
    Call::Load,
    Call::List,
    Call::Create,
    Call::Replace,
    Call::Rename,
    Call::Delete,
    Call::Overwrite,
];

/// Two files: the database and one that is to take its place.
pub(crate) fn prepare(disk: &mut Disk) {
    disk.put(&path(NAME), OLD);
    disk.put(&path("prepared.new"), NEW);
}

/// What came out, as text. Two results are the same if their texts are.
pub(crate) fn make(call: Call, target: &mut Smb, user: &User) -> Result<String> {
    let done = |()| "done".to_owned();
    match call {
        Call::Look => {
            let look = target.look(Place::Database, user)?;
            Ok(format!("{look:?}"))
        }
        Call::Load => {
            let content = target.load(Place::Database, LIMIT, user)?;
            assert!(content.len() <= usize::try_from(LIMIT).unwrap());
            Ok(String::from_utf8_lossy(&content).into_owned())
        }
        Call::List => {
            let list = target.list(Folder::OfDatabase, user)?;
            for item in &list.items {
                assert!(!item.name.contains(['/', '\\', '\0', ':']));
                assert!(!matches!(item.name.as_str(), "" | "." | ".."));
            }
            Ok(format!("{list:?}"))
        }
        Call::Create => target
            .write(OTHER, NEW, Condition::IfMissing, user)
            .map(done),
        Call::Replace => target
            .rename(PREPARED, Place::Database, Existing::Replace, user)
            .map(done),
        Call::Rename => target
            .rename(PREPARED, OTHER, Existing::Keep, user)
            .map(done),
        Call::Delete => target.delete(PREPARED, user).map(done),
        Call::Overwrite => target
            .write(Place::Database, NEW, Condition::OverwriteUnseen, user)
            .map(done),
    }
}

impl Call {
    /// Whether it is unknown what has happened if the answer to this request does
    /// not come. `None` if it does not even matter.
    pub(crate) fn is_unknown_without(self, command: Command) -> Option<bool> {
        let is_before = matches!(
            command,
            Command::Negotiate | Command::SessionSetup | Command::TreeConnect | Command::Ioctl
        );
        match (self, command) {
            _ if is_before => Some(false),
            (Self::Look, _) => Some(false),
            // What was asked for has happened already.
            (Self::Load | Self::List | Self::Replace | Self::Rename, Command::Close) => None,
            (Self::Load | Self::List, _) => Some(false),
            (Self::Create | Self::Overwrite, _) => Some(true),
            (Self::Replace | Self::Rename | Self::Delete, Command::Create) => Some(false),
            (Self::Replace | Self::Rename | Self::Delete, _) => Some(true),
        }
    }
}
