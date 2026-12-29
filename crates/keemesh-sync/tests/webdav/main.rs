//! Tests of the WebDAV target against small servers in the same process
//! (TEST-20, TEST-21).
//!
//! The servers do what the tests want, right or wrong. That real servers behave in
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

mod answers;
mod browser;
mod certificates;
mod changes;
mod disk;
mod examination;
mod files;
mod lists;
mod logins;
mod mutations;
mod raw;
mod real;
mod server;
#[path = "../support/mod.rs"]
mod support;
mod ways;
mod whole;
