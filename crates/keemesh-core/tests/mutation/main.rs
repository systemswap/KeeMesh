//! Random damage behind the password (TEST-31).
//!
//! Somebody who shares a database can put anything into it, and all checks of
//! the encryption still say that the file is good. These tests take good
//! files apart, change one of the parts at random, and pack them again with
//! hashes, codes and checksums that fit. Every file has to be an error or a
//! database with which everything works: it is searched, its references and
//! one-time codes are computed, it is changed, saved and opened again, and
//! nothing is lost on the way.
//!
//! A few files are tried in every test run. A long run uses processes of
//! their own, over which the operating system watches:
//!
//! ```text
//! KEEMESH_MUTATION_SECONDS=1200 cargo test --release -p keemesh-core \
//!     --test mutation -- --ignored --nocapture a_long_run
//! ```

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
#[path = "../file_layer/guard.rs"]
#[allow(dead_code)]
mod guard;
#[path = "../edit/maker.rs"]
#[allow(dead_code)]
mod maker;
#[path = "../edit/objects.rs"]
#[allow(dead_code)]
mod objects;
#[path = "../edit/rules.rs"]
mod rules;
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

mod bytes;
mod inventory;
mod journey;
mod key_files;
mod parts;
mod run;
mod tree;
mod values;
