//! Tests of what a merge of two versions of a database needs.

// Helpers of tests may fail loudly, like the tests themselves.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::print_stdout,
    clippy::print_stderr
)]

// The helpers of the other tests. Not all of them are needed here.
#[path = "../file_layer/compare.rs"]
#[allow(dead_code)]
mod compare;
#[path = "../document/doc.rs"]
#[allow(dead_code)]
mod doc;
#[path = "../edit/example.rs"]
#[allow(dead_code)]
mod example;
#[path = "../file_layer/forge.rs"]
#[allow(dead_code)]
mod forge;
#[path = "../file_layer/support.rs"]
#[allow(dead_code)]
mod support;
#[path = "../file_layer/xml.rs"]
#[allow(dead_code)]
mod xml;

mod checks;
mod files;
mod repairs;
