//! A change when there is no memory for it (KDBX-07).
//!
//! The case runs in a process of its own, because the limit is one for the
//! whole process.

use std::{fs, process::Command};

use keemesh_core::model::{Entry, Uuid};
use keemesh_platform::testing::TestFolder;

use super::*;
use crate::testing::open;

/// Tells the child process that it is the one with the limit.
const CASE: &str = "KEEMESH_LITTLE_MEMORY";

/// Allows this process only a few more bytes than it has.
fn limit_memory(more: u64) {
    let status = fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find_map(|line| line.strip_prefix("VmSize:"));
    let size = line.unwrap().split_whitespace().next().unwrap();
    let limit = (size.parse::<u64>().unwrap() << 10) + more;
    let process = std::process::id().to_string();
    let mut command = Command::new("prlimit");
    command.args(["--pid", &process, &format!("--as={limit}:")]);
    assert!(command.status().unwrap().success());
}

fn change_with_little_memory() {
    let folder = TestFolder::new();
    let mut session = open(&folder.path().join("example.kdbx"));
    let filled = session.change(|database, _| {
        let entry = |number: u32| {
            let mut bytes = [1; 16];
            bytes[..4].copy_from_slice(&number.to_le_bytes());
            let mut entry = Entry::with_uuid(Uuid::from_bytes(bytes));
            entry.current.set_field("Title", "Example".into(), false);
            entry
        };
        database.root.entries = (0..40_000).map(entry).collect();
        Ok(())
    });
    filled.unwrap();
    let revision = session.revision;
    // The copy needs several times as much.
    limit_memory(4 << 20);
    let result = session.change(|database, _| {
        database.root.entries.clear();
        Ok(())
    });
    assert_eq!(result, Err(Error::Core(keemesh_core::Error::OutOfMemory)));
    assert_eq!(session.database().unwrap().root.entries.len(), 40_000);
    assert_eq!(session.revision, revision);
    limit_memory(1 << 30);
    let result = session.change(|database, _| {
        database.root.entries.clear();
        Ok(())
    });
    assert_eq!(result, Ok(()));
    assert!(session.database().unwrap().root.entries.is_empty());
}

#[test]
fn a_change_without_memory_changes_nothing() {
    if std::env::var_os(CASE).is_some() {
        return change_with_little_memory();
    }
    let test = "session::memory_tests::a_change_without_memory_changes_nothing";
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture", "--test-threads=1"])
        .env(CASE, "")
        // Otherwise each thread has a block of addresses in reserve, which the
        // limit does not take away.
        .env("MALLOC_ARENA_MAX", "1")
        .output()
        .unwrap();
    let output = String::from_utf8_lossy(&child.stdout);
    let error = String::from_utf8_lossy(&child.stderr);
    let has_passed = child.status.success() && output.contains("1 passed");
    assert!(has_passed, "{}: {output}{error}", child.status);
}
