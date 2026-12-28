//! Tests of the file layer from outside: against files of another program,
//! against files that no program writes, and against hostile files.
//!
//! What another program says about a file comes from `keepassxc-cli` and from
//! the crate `keepass`. Neither is part of the program. If `keepassxc-cli` is
//! not installed, the tests that call it say so and pass.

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
mod header;
mod hostile;
mod mutants;
mod payload;
mod saving;
mod secrets;
mod support;
mod xml;
