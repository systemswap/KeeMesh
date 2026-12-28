//! What is done with a file has its bounds too, not only reading it: a small
//! file can hold content that needs gigabytes or hours later on (KDBX-07,
//! TEST-31).
//!
//! Each case runs in a process of its own. It prepares its input, then the
//! operating system allows it only a little more memory, and the time counts
//! from there. A case that needs more fails or is ended, and the other tests
//! go on.

#![cfg(target_os = "linux")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::print_stdout,
    clippy::print_stderr
)]

#[path = "../file_layer/compare.rs"]
#[allow(dead_code)]
mod compare;
#[path = "../document/doc.rs"]
#[allow(dead_code)]
mod doc;
#[path = "../file_layer/forge.rs"]
#[allow(dead_code)]
mod forge;
#[path = "../icon/png.rs"]
#[allow(dead_code)]
mod png;
#[path = "../file_layer/support.rs"]
#[allow(dead_code)]
mod support;
#[path = "../file_layer/xml.rs"]
#[allow(dead_code)]
mod xml;

mod addresses;
mod copying;
mod editing;
mod header;
mod header_hash;
mod icons;
mod merging;
mod one_time_codes;
mod reading;
mod references;
mod searching;
mod tags;
mod unpacking;

use std::process::Command;

use keemesh_core::Error;

/// What a case does after its preparation. It says how it went.
type Work = Box<dyn FnOnce() -> String>;

/// Names the case for the child process.
const CASE: &str = "KEEMESH_TEST_CASE";

/// Memory that a case may need besides its input, in MiB.
const MEMORY: u64 = 48;

/// Milliseconds that a case may compute. Without optimisation everything is
/// slower.
const TIME: u64 = if cfg!(debug_assertions) { 30_000 } else { 4000 };

/// MiB of address space of this process.
fn address_space() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find_map(|line| line.strip_prefix("VmSize:"));
    let kib: u64 = line
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    kib / 1024
}

/// Takes the memory that is still allowed, except for a block of `bytes` and
/// what is left in pieces of a few KiB. Without this, a list that does not
/// fit into the limit can still find room where the input was prepared. The
/// result holds the memory.
fn leave_only(bytes: usize) -> Vec<Vec<u8>> {
    let mut left = Vec::<u8>::new();
    left.try_reserve_exact(bytes).unwrap();
    let mut taken = Vec::with_capacity(1 << 16);
    for size in [1 << 20, 64 << 10, 4 << 10] {
        while taken.len() < taken.capacity() {
            let mut block = Vec::new();
            if block.try_reserve_exact(size).is_err() {
                break;
            }
            taken.push(block);
        }
    }
    taken
}

/// `done`, or the code of the error.
fn code<T>(result: Result<T, Error>) -> &'static str {
    result.map_or_else(|error| error.code(), |_| "done")
}

/// Milliseconds that this thread has computed. The time on the clock would
/// depend on what else the computer does.
fn computed() -> u64 {
    let times = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap();
    let nanoseconds: u64 = times.split_whitespace().next().unwrap().parse().unwrap();
    nanoseconds / 1_000_000
}

/// Runs a case of `cases` in a process of its own and compares what it says.
/// `test` is the name of the test that calls this function.
fn assert_says(test: &str, prepare: fn() -> Work, expected: &str) {
    if std::env::var(CASE).is_ok_and(|name| name == test) {
        let work = prepare();
        let limit = format!("--as={}", (address_space() + MEMORY) << 20);
        let process = std::process::id().to_string();
        let mut limiting = Command::new("prlimit");
        assert!(
            limiting
                .args(["--pid", &process, &limit])
                .status()
                .unwrap()
                .success()
        );
        let start = computed();
        let result = work();
        println!("\nresult {} {result}", computed() - start);
        return;
    }
    let child = Command::new("prlimit")
        .args(["--cpu=120:125", "--core=0"])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture", "--test-threads=1"])
        .env(CASE, test)
        .output()
        .expect("prlimit is needed for this test");
    let output = String::from_utf8_lossy(&child.stdout);
    let result = output.lines().find_map(|line| line.strip_prefix("result "));
    let Some((time, result)) = result.and_then(|result| result.split_once(' ')) else {
        let error = String::from_utf8_lossy(&child.stderr);
        panic!("{test} was ended, {}: {error}", child.status);
    };
    assert_eq!(result, expected, "{test}");
    let time: u64 = time.parse().unwrap();
    assert!(time <= TIME, "{test} has computed for {time} ms");
}
