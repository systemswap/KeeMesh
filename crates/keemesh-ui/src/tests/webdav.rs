//! The WebDAV server of the tests of the other crates, for the setup of a central
//! file in the window.

#![allow(dead_code)]
#![allow(clippy::expect_used, clippy::panic)]
#![allow(clippy::print_stdout, clippy::print_stderr)]

#[path = "../../../keemesh-sync/tests/webdav/disk.rs"]
pub(super) mod disk;
#[path = "../../../keemesh-service/src/testing/door.rs"]
pub(super) mod door;
#[path = "../../../keemesh-sync/tests/webdav/server.rs"]
pub(super) mod server;
#[path = "../../../keemesh-sync/tests/support/mod.rs"]
pub(super) mod support;
