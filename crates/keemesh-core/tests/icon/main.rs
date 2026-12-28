//! Tests of the check of images that are to become icons (ICON-11 to
//! ICON-14): the variants of both formats, and hostile files.

// Helpers of tests may fail loudly, like the tests themselves.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::print_stdout,
    clippy::print_stderr
)]

#[path = "../file_layer/guard.rs"]
#[allow(dead_code)]
mod guard;

mod costly;
mod formats;
mod hostile;
mod jpeg;
mod mutation;
mod png;
