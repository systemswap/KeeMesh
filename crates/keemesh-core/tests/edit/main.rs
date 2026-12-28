//! Tests of the changes to a database.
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

// The helpers of the file layer and of the document. Not all of them are
// needed here.
#[path = "../file_layer/cli.rs"]
#[allow(dead_code)]
mod cli;
#[path = "../file_layer/compare.rs"]
#[allow(dead_code)]
mod compare;
#[path = "../document/doc.rs"]
#[allow(dead_code)]
mod doc;
#[path = "../file_layer/forge.rs"]
#[allow(dead_code)]
mod forge;
#[path = "../file_layer/optional.rs"]
#[allow(dead_code)]
mod optional;
#[path = "../document/schema.rs"]
#[allow(dead_code)]
mod schema;
#[path = "../file_layer/support.rs"]
#[allow(dead_code)]
mod support;
#[path = "../file_layer/xml.rs"]
#[allow(dead_code)]
mod xml;

mod codes;
mod create;
mod deleting;
mod entries;
mod example;
mod groups;
mod history;
mod icons;
mod kept;
// The target `original` needs more of it.
#[allow(dead_code)]
mod maker;
mod memory;
mod moving;
mod objects;
mod parts;
mod performance;
mod random;
mod rules;
mod settings;
mod steps;
