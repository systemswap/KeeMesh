//! KeeMesh against the original, the program of the author of the format
//! (TEST-03, TEST-04, KDBX-12).
//!
//! The original is driven through its scripting tool. It is not part of this
//! repository: the variable `KEEMESH_KPSCRIPT` names a program that takes the
//! arguments of KPScript. On Windows that is `KPScript.exe` itself, elsewhere
//! `tools/kpscript-mono.sh`. Without the variable the tests say that they
//! did nothing and pass, unless `KEEMESH_NO_SKIPS` forbids it.
//!
//! Where the original does something else with the same content, the rule is
//! named in `judge.rs` and applied to what is expected. Everything else has
//! to be equal.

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
#[path = "../file_layer/cli.rs"]
#[allow(dead_code)]
mod cli;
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
#[path = "../edit/maker.rs"]
#[allow(dead_code)]
mod maker;
#[path = "../document/models.rs"]
#[allow(dead_code)]
mod models;
#[path = "../file_layer/optional.rs"]
#[allow(dead_code)]
mod optional;
#[path = "../file_layer/samples.rs"]
#[allow(dead_code)]
mod samples;
#[path = "../edit/steps.rs"]
#[allow(dead_code)]
mod steps;
#[path = "../file_layer/support.rs"]
#[allow(dead_code)]
mod support;
#[path = "../file_layer/xml.rs"]
#[allow(dead_code)]
mod xml;

mod changes;
mod codes;
mod corpus;
mod header_hash;
mod history;
mod judge;
mod key_files;
mod merging;
mod names;
mod random;
mod references;
mod second;
mod settings;
mod there_and_back;
mod tool;
mod unusual;
mod unusual_documents;
