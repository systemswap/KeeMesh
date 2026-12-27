//! Application logic of KeeMesh without a user interface: one session per
//! open database, locking, device configuration, clipboard handling and the
//! control of the sync.
//!
//! Sessions share no mutable data: locking, saving, sync and errors of one
//! database do not affect another.

#![forbid(unsafe_code)]
