//! Sync of KeeMesh: the common interface of all sync targets, the targets
//! themselves (local path, WebDAV, SMB) and the procedure that merges the
//! local copy of a database with a target and verifies what was written.
//!
//! This crate knows no user interface.

#![forbid(unsafe_code)]
