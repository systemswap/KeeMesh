//! Sync of KeeMesh: the common interface of all sync targets, and the procedure
//! that merges the local copy of a database with its targets and verifies what
//! was written.
//!
//! * [`target`]: what every target can do, whether it is a folder or a server.
//! * [`fingerprint`]: what is remembered of a target, and whether that proves
//!   that nothing has changed there.
//! * [`decide`]: what to do next. No input and no output, only decisions.
//! * [`status`]: how a target stands afterwards.
//!
//! This crate knows no user interface.

#![forbid(unsafe_code)]

pub mod decide;
pub mod fingerprint;
pub mod status;
pub mod target;
