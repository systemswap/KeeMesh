//! Sync of KeeMesh: the common interface of all sync targets, and the procedure
//! that merges the local copy of a database with its targets and verifies what
//! was written.
//!
//! * [`target`]: what every target can do, whether it is a folder or a server.
//! * [`fingerprint`]: what is remembered of a target, and whether that proves
//!   that nothing has changed there.
//!
//! This crate knows no user interface.

#![forbid(unsafe_code)]

pub mod fingerprint;
pub mod target;
