//! Sync of KeeMesh: the common interface of all sync targets, and the procedure
//! that merges the local copy of a database with its targets and verifies what
//! was written.
//!
//! * [`target`]: what every target can do, whether it is a folder or a server.
//! * [`fingerprint`]: what is remembered of a target, and whether that proves
//!   that nothing has changed there.
//! * [`decide`]: what to do next. No input and no output, only decisions.
//! * [`procedure`]: does it, for all targets of a database.
//! * [`local`]: what the procedure needs of the open database and its file.
//! * [`status`] and [`summary`]: what the user is told afterwards.
//! * [`smb`]: a file in a network share as a target.
//! * [`webdav`]: a file on a WebDAV server as a target.
//! * [`tls`]: encrypted connections, and which certificate a server has to have.
//! * [`setup`]: what the setup of the targets in a network has in common.
//! * [`browse`]: the folders of a server, before it is known which file is the
//!   target.
//! * [`names`]: what no name of a file may contain.
//!
//! # Nothing gets lost
//!
//! Every device has a complete working copy, and everything rests on that.
//!
//! 1. The working copy is replaced only by the result of a merge that contains
//!    it, and only by the module that saves it atomically.
//! 2. A target is written only if it still has the version that went into the
//!    merge (SYNC-26), and never if it could not be read (SYNC-29a).
//! 3. A change has arrived when it was read back (SYNC-27), not before.
//! 4. An error after something was sent means that nobody knows what happened.
//!    The next step looks at the target (SYNC-29b).
//! 5. "Nothing has changed" is claimed only if it is certain (SYNC-10). In every
//!    doubt the file is loaded and merged. That costs time, not data.
//! 6. Another device can overwrite a version at a target that does not check
//!    versions itself. What is lost there is still in the working copy of the
//!    device that wrote it, and comes back with its next sync.
//!
//! This crate knows no user interface.

#![forbid(unsafe_code)]

mod address;
pub mod browse;
mod connection;
pub mod decide;
pub mod fingerprint;
pub mod local;
pub mod names;
pub mod procedure;
pub mod setup;
pub mod smb;
pub mod status;
pub mod summary;
pub mod target;
pub mod tls;
mod ways;
pub mod webdav;
