//! The WebDAV server of the tests of `keemesh-sync`, for the setup and the syncs of
//! this crate.

#![allow(dead_code)]

pub(crate) use super::support;

#[path = "../../../keemesh-sync/tests/webdav/disk.rs"]
pub(crate) mod disk;
#[path = "../../../keemesh-sync/tests/webdav/server.rs"]
pub(crate) mod server;
