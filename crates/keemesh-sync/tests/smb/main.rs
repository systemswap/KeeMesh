//! Tests of the SMB target against a small server in the same process (TEST-20,
//! TEST-21).
//!
//! The server does what the tests want, right or wrong. That real servers behave in
//! the same way is not shown here, only that nothing is believed that is not
//! certain. The module `real` has the tests against a real one.

// Helpers of tests may fail loudly, like the tests themselves.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::print_stdout,
    clippy::print_stderr
)]

mod breaks;
mod browser;
mod calls;
mod connection;
mod disk;
mod files;
mod logins;
mod mutations;
mod names;
mod ntlm;
mod protection;
mod real;
mod requests;
mod server;
mod sessions;
mod shares;
#[path = "../support/mod.rs"]
mod support;
mod whole;
