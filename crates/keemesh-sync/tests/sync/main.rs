//! Tests of the sync procedure with devices and targets in memory (TEST-20,
//! TEST-22).

// Helpers of tests may fail loudly, like the tests themselves.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::print_stdout,
    clippy::print_stderr
)]

mod actions;
mod cases;
mod connection;
mod contents;
mod device;
mod format;
mod judge;
mod network;
mod other_program;
mod random;
mod server;
mod stage;
#[path = "../support/mod.rs"]
mod support;
