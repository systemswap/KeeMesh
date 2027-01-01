//! Tests of the document inside a file and of the way from a file to a
//! database and back.
//!
//! Some tests use `keepassxc-cli`, `xmllint` and the schema of the format. If
//! one of them is not there, the test says so and passes, unless
//! `KEEMESH_NO_SKIPS` forbids it. The variable `KEEMESH_KDBX_SCHEMA` names the
//! file with the schema.

// Helpers of tests may fail loudly, like the tests themselves.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::print_stdout,
    clippy::print_stderr
)]

// The helpers of the file layer. Not all of them are needed here.
#[path = "../file_layer/cli.rs"]
#[allow(dead_code)]
mod cli;
#[path = "../file_layer/compare.rs"]
#[allow(dead_code)]
mod compare;
#[path = "../file_layer/forge.rs"]
#[allow(dead_code)]
mod forge;
#[path = "../file_layer/guard.rs"]
#[allow(dead_code)]
mod guard;
#[path = "../file_layer/optional.rs"]
#[allow(dead_code)]
mod optional;
#[path = "../file_layer/others.rs"]
#[allow(dead_code)]
mod others;
#[path = "../file_layer/samples.rs"]
#[allow(dead_code)]
mod samples;
#[path = "../file_layer/support.rs"]
#[allow(dead_code)]
mod support;
#[path = "../file_layer/xml.rs"]
#[allow(dead_code)]
mod xml;

mod attributes;
mod conformance;
mod doc;
mod elements;
mod grammar;
mod hostile;
mod identify;
mod keep;
// The target `original` needs more of it.
#[allow(dead_code)]
mod models;
mod newer;
mod performance;
mod random;
mod references;
mod refuse;
mod roundtrip;
mod schema;
