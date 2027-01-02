//! The one place that calls the original.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Condvar, Mutex},
};

use keemesh_core::model::Time;

use crate::{
    optional::{Tool, skip},
    support::{TestKey, scratch_file},
};

/// Name of the variable for the program to call.
const PROGRAM: &str = "KEEMESH_KPSCRIPT";

/// What the tool says at the end if everything went well.
const SUCCESS: &str = "OK: Operation completed successfully.";

/// The export of a whole database.
const XML: &str = "KeePass XML (2.x)";
/// The export to KDBX 3.1. The original never saves a file in it.
pub(crate) const KDBX_3_1: &str = "KeePass KDBX (2.34, Old Format)";

/// Calls that run at the same time, over all tests. Each of them starts a
/// whole program.
const MOST_CALLS: usize = 16;

static CALLS: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());

/// The place of a call among those that may run.
struct Slot;

impl Slot {
    fn wait() -> Slot {
        let (count, changed) = &CALLS;
        let running = count.lock().unwrap();
        let mut running = changed
            .wait_while(running, |running| *running >= MOST_CALLS)
            .unwrap();
        *running += 1;
        Slot
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let (count, changed) = &CALLS;
        *count.lock().unwrap() -= 1;
        changed.notify_one();
    }
}

/// The moments between which the original did something.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Span {
    pub(crate) start: Time,
    pub(crate) end: Time,
}

impl Span {
    /// For something that was made long ago: contains no time.
    pub(crate) fn never() -> Self {
        Span {
            start: Time::from_seconds(1),
            end: Time::from_seconds(0),
        }
    }

    pub(crate) fn contains(self, time: Time) -> bool {
        (self.start..=self.end).contains(&time)
    }
}

/// What the original has made of a file.
pub(crate) struct Made {
    pub(crate) data: Vec<u8>,
    pub(crate) span: Span,
}

pub(crate) struct Original {
    program: OsString,
}

impl Original {
    /// The tool, or `None` with a note if there is none.
    pub(crate) fn find() -> Option<Self> {
        let program = std::env::var_os(PROGRAM).filter(|program| !program.is_empty());
        if program.is_none() {
            skip(Tool::Original, &format!("{PROGRAM} does not name it"));
        }
        Some(Original { program: program? })
    }

    /// Runs one command on a file and returns what the tool says.
    fn call(
        &self,
        command: &str,
        file: &Path,
        key: &TestKey,
        arguments: &[String],
    ) -> Result<String, String> {
        let mut call = Command::new(&self.program);
        call.arg(format!("-c:{command}")).arg(file);
        if let Some(password) = &key.password {
            call.arg(format!("-pw:{password}"));
        }
        if let Some(content) = &key.key_file {
            let path = scratch_file("key");
            std::fs::write(&path, content).expect("a test file");
            call.arg(format!("-keyfile:{}", path.to_str().expect("UTF-8")));
        }
        call.args(arguments).stdin(Stdio::null());
        let output = {
            let _slot = Slot::wait();
            call.output().expect("the original starts")
        };
        let said = String::from_utf8_lossy(&output.stdout).into_owned();
        let is_error = |line: &str| line.starts_with("E: ");
        let is_good = said.lines().any(|line| line.trim_end() == SUCCESS);
        if output.status.success() && is_good && !said.lines().any(is_error) {
            Ok(said)
        } else {
            let more = String::from_utf8_lossy(&output.stderr);
            Err(format!("{command}: {}: {said}{more}", output.status))
        }
    }

    /// Runs a command that only reads.
    pub(crate) fn ask(
        &self,
        data: &[u8],
        key: &TestKey,
        command: &str,
        arguments: &[&str],
    ) -> Result<(String, Span), String> {
        let file = new_file(data);
        let arguments: Vec<String> = arguments.iter().map(|&text| text.into()).collect();
        let start = Time::now();
        let said = self.call(command, &file, key, &arguments)?;
        Ok((
            said,
            Span {
                start,
                end: Time::now(),
            },
        ))
    }

    /// Runs a command that changes the file, and returns the changed file.
    pub(crate) fn change(
        &self,
        data: &[u8],
        key: &TestKey,
        command: &str,
        arguments: &[&str],
    ) -> Result<Made, String> {
        let file = new_file(data);
        let arguments: Vec<String> = arguments.iter().map(|&text| text.into()).collect();
        let start = Time::now();
        self.call(command, &file, key, &arguments)?;
        let span = Span {
            start,
            end: Time::now(),
        };
        let data = std::fs::read(&file).expect("the changed file");
        Ok(Made { data, span })
    }

    /// Merges the source into the target. Returns what both files have then:
    /// the target first.
    pub(crate) fn merge(
        &self,
        target: &[u8],
        source: &[u8],
        key: &TestKey,
    ) -> Result<(Made, Vec<u8>), String> {
        let source = new_file(source);
        let argument = format!("-File:{}", source.to_str().expect("UTF-8"));
        let made = self.change(target, key, "Sync", &[&argument])?;
        Ok((made, std::fs::read(&source).expect("the other file")))
    }

    /// The whole content in another form.
    pub(crate) fn export_as(
        &self,
        data: &[u8],
        key: &TestKey,
        format: &str,
    ) -> Result<Made, String> {
        let (file, target) = (new_file(data), scratch_file("export"));
        let arguments = [
            format!("-Format:{format}"),
            format!("-OutFile:{}", target.to_str().expect("UTF-8")),
        ];
        let start = Time::now();
        self.call("Export", &file, key, &arguments)?;
        let span = Span {
            start,
            end: Time::now(),
        };
        let data = std::fs::read(&target).expect("the export");
        Ok(Made { data, span })
    }

    /// The whole content as readable XML.
    pub(crate) fn export(&self, data: &[u8], key: &TestKey) -> Result<Made, String> {
        self.export_as(data, key, XML)
    }
}

fn new_file(data: &[u8]) -> PathBuf {
    let file = scratch_file("original.kdbx");
    std::fs::write(&file, data).expect("a test file");
    file
}

/// Does the same with each item, several at the same time, and keeps the
/// order. A test that has a call for each of a hundred files takes seconds
/// that way.
pub(crate) fn each<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    std::thread::scope(|scope| {
        let threads: Vec<_> = items
            .iter()
            .map(|item| scope.spawn(|| work(item)))
            .collect();
        let results = threads.into_iter().map(|thread| {
            thread
                .join()
                .unwrap_or_else(|error| std::panic::resume_unwind(error))
        });
        results.collect()
    })
}
