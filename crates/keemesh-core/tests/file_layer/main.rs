//! Tests of the file layer from outside: against files of another program,
//! against files that no program writes, and against hostile files.
//!
//! What another program says about a file comes from `keepassxc-cli` and from
//! the crate `keepass`. Neither is part of the program. If `keepassxc-cli` is
//! not installed, the tests that call it say so and pass, unless
//! `KEEMESH_NO_SKIPS` forbids it.

// Helpers of tests may fail loudly, like the tests themselves.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::print_stdout,
    clippy::print_stderr
)]

mod cli;
mod compare;
mod corpus;
mod derivation;
mod forge;
mod guard;
mod header;
mod hostile;
mod layout;
mod mutants;
mod optional;
mod others;
mod payload;
#[cfg(target_os = "linux")]
mod peak;
#[cfg(target_os = "linux")]
mod remains;
mod samples;
mod saving;
mod secrets;
mod seeds;
mod support;
mod xml;
