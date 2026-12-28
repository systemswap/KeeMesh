//! Opens hostile files in processes of their own, with a limit for time and
//! memory. A file that ends the process does not end the tests.

use std::{
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// Seconds that a process may compute. The time on the clock would depend on
/// what else the computer does. The system ends the process with `SIGXCPU`.
const CPU_LIMIT: u64 = 20;

/// Ends a process that waits for something without computing.
const TIME_LIMIT: Duration = Duration::from_secs(180);

/// Names the file for the child process.
pub(crate) const FILE_VARIABLE: &str = "KEEMESH_TEST_FILE";

/// What the child process says about its file.
pub(crate) fn report(code: &str) {
    println!("\nresult {code} {}", peak_memory());
}

/// Largest resident memory of this process so far, in MiB.
pub(crate) fn peak_memory() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find_map(|line| line.strip_prefix("VmHWM:"));
    let kib = line.and_then(|line| line.split_whitespace().next()?.parse::<u64>().ok());
    kib.unwrap_or_default() / 1024
}

pub(crate) struct Attempt {
    pub(crate) code: String,
    pub(crate) peak: u64,
    pub(crate) seconds: f64,
}

/// Runs a test of this program in a process of its own. The test finds the
/// path of the file in [`FILE_VARIABLE`] and ends with [`report`].
pub(crate) fn attempt(test: &str, file: &Path, address_space: u64) -> Attempt {
    let start = Instant::now();
    let mut child = Command::new("prlimit")
        .arg(format!("--as={address_space}"))
        // The second number has to be larger, or the signal is `SIGKILL`.
        .arg(format!("--cpu={CPU_LIMIT}:{}", CPU_LIMIT + 5))
        .arg("--core=0")
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", test])
        .args(["--ignored", "--nocapture", "--test-threads=1"])
        .env(FILE_VARIABLE, file)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("prlimit is needed for this test");
    // The child writes a few lines only, so the pipes never fill up.
    let mut in_time = true;
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > TIME_LIMIT {
            in_time = false;
            child.kill().unwrap();
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let seconds = start.elapsed().as_secs_f64();
    let output = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    let result = text.lines().find_map(|line| {
        let (code, peak) = line.strip_prefix("result ")?.split_once(' ')?;
        Some((code.to_string(), peak.parse().ok()?))
    });
    let (code, peak) = match result {
        Some(result) if output.status.success() => result,
        _ if !in_time => ("TIME LIMIT".into(), 0),
        _ => {
            let error = String::from_utf8_lossy(&output.stderr);
            (format!("ENDED {}: {error}", output.status), 0)
        }
    };
    Attempt {
        code,
        peak,
        seconds,
    }
}
