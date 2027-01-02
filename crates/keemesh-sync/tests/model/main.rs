//! A small world of its own for the question of all questions: is there any way on
//! which something that a user has entered and saved is nowhere any more, or on which
//! a file stays at the target that nobody can open (SYNC-23, TEST-20, TEST-22)?
//!
//! It shares nothing with the other tests of the procedure. The databases and their
//! files are real, the places are in memory, and a [`book`] says what the users have
//! entered. Where a number of steps is small, every way is gone, not only some of them.
//!
//! Usually only a part is played. These variables change that:
//!
//! * `KEEMESH_MODEL_LONG`: every way, which takes about an hour.
//! * `KEEMESH_SEEDS` and `KEEMESH_FIRST_SEED`: how many random plays, and which.
//! * `KEEMESH_MODEL_FOLDER`: a folder for the numbers and the first case of each finding.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::print_stdout,
    clippy::print_stderr
)]

mod acts;
mod book;
mod breaks;
mod clocks;
mod device;
mod family;
mod faults;
mod findings;
mod meddling;
mod older;
mod orders;
mod original;
mod place;
mod stale;
mod truth;
mod turns;
mod twice;
mod way;
