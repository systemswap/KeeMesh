//! Every hostile file gives an error or opens. It never ends the program,
//! never takes long and never needs much memory (TEST-31, KDBX-07).
//!
//! The same files are tried twice: here with small limits as part of every
//! test run, and on demand each in a process of its own, with the real limits
//! and with the operating system watching over memory and time:
//!
//! ```text
//! cargo test -p keemesh-core --test file_layer -- --ignored --nocapture hostile
//! ```

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use keemesh_core::{
    Error,
    crypto::{NewInnerKey, NoControl},
    kdbx::{Confirmed, Content, Limits, LockedFile, Threshold, TransformedKey, UnlockedFile, save},
};

use crate::{
    mutants::{self, Mutant},
    support::{TestKey, default_key, scratch_file, writable},
};

const SMALL: Limits = Limits {
    file_size: 16 << 20,
    payload: 8 << 20,
    argon2_memory: Threshold {
        confirm_from: 4 << 20,
        maximum: 1 << 30,
    },
    argon2_iterations: Threshold {
        confirm_from: 8,
        maximum: 1 << 20,
    },
    argon2_parallelism: Threshold {
        confirm_from: 65,
        maximum: 1024,
    },
    aes_kdf_rounds: Threshold {
        confirm_from: 100_000,
        maximum: 1 << 40,
    },
};

/// Families of which no file may open: they are not what their hashes say.
const NEVER_OPENS: [&str; 7] = [
    "truncated",
    "changed",
    "changed header",
    "many header fields",
    "blocks of version 4",
    "truncated compressed content",
    "decompression bomb",
];

fn open(
    data: &[u8],
    key: &TestKey,
    limits: &Limits,
) -> Result<(UnlockedFile, TransformedKey), Error> {
    LockedFile::read(data, limits)?.unlock(&key.composite(), &Confirmed::nothing(), &NoControl)
}

/// What was opened can be saved, and nothing of it is lost.
fn assert_saves(name: &str, file: &UnlockedFile, key: &TransformedKey) {
    let content = Content {
        xml: file.payload.xml.expose(),
        attachments: &file.payload.attachments,
        inner_key: NewInnerKey::generate().unwrap(),
    };
    let settings = writable(&file.settings);
    let saved = save(content, &settings, key, &SMALL).unwrap();
    let (again, _) = open(&saved, &default_key(), &SMALL).unwrap();
    assert_eq!(
        again.payload.xml.expose(),
        file.payload.xml.expose(),
        "{name}"
    );
    let attachments = |file: &UnlockedFile| {
        let attachments = file.payload.attachments.iter();
        attachments
            .map(|a| (a.is_protected(), a.data().expose().to_vec()))
            .collect::<Vec<_>>()
    };
    assert_eq!(attachments(&again), attachments(file), "{name}");
    assert_eq!(
        again.remarks.unknown_parts, file.remarks.unknown_parts,
        "{name}"
    );
    assert!(!again.remarks.trailing_data, "{name}");
}

#[test]
fn hostile_files_are_errors() {
    let mut files = mutants::all();
    files.extend(mutants::bombs(&[100]));
    let key = default_key();
    let mut opened: BTreeMap<&str, usize> = BTreeMap::new();
    let mut codes: BTreeMap<&str, usize> = BTreeMap::new();
    for Mutant { family, name, data } in &files {
        let start = Instant::now();
        let result = open(data, &key, &SMALL);
        let elapsed = start.elapsed();
        assert!(elapsed < Duration::from_secs(5), "{family}, {name}");
        match result {
            Ok((file, key)) => {
                assert!(!NEVER_OPENS.contains(family), "{family}, {name}");
                assert_saves(name, &file, &key);
                *opened.entry(family).or_default() += 1;
            }
            Err(error) => *codes.entry(error.code()).or_default() += 1,
        }
    }
    assert_eq!(opened.get("untouched"), Some(&2));
    // The files reach all the checks, not only the first ones.
    for code in [
        "not-kdbx",
        "unsupported-version",
        "wrong-key",
        "damaged-header",
        "damaged-header-hash",
        "damaged-block-frame",
        "damaged-block-hash",
        "damaged-padding",
        "damaged-compression",
        "damaged-inner-header",
        "damaged-xml",
        "unknown-cipher",
        "unknown-compression",
        "unknown-kdf",
        "unknown-inner-stream",
        "kdf-parameter-missing",
        "kdf-parameter-wrong-type",
        "kdf-parameter-out-of-range",
        "kdf-parameter-not-supported",
        "limit-exceeded",
        "confirmation-needed",
    ] {
        assert!(codes.contains_key(code), "{code}: {codes:?}");
    }
}

/// Address space for a child process. The largest key derivation that needs
/// no confirmation takes one GiB, a full payload half of it.
const ADDRESS_SPACE: u64 = 2 << 30;
const TIME_LIMIT: Duration = Duration::from_secs(20);
const WORKERS: usize = 4;
const FILE_VARIABLE: &str = "KEEMESH_TEST_FILE";

/// The child process: opens one file and says how it went.
#[test]
#[ignore = "started by another test"]
fn hostile_attempt() {
    let Ok(path) = std::env::var(FILE_VARIABLE) else {
        return;
    };
    let data = std::fs::read(path).unwrap();
    let result = open(&data, &default_key(), &Limits::DESKTOP);
    let code = result.map_or_else(|error| error.code(), |_| "opened");
    println!("\nresult {code} {}", peak_memory());
}

/// Largest resident memory of this process so far, in MiB.
fn peak_memory() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find_map(|line| line.strip_prefix("VmHWM:"));
    let kib = line.and_then(|line| line.split_whitespace().next()?.parse::<u64>().ok());
    kib.unwrap_or_default() / 1024
}

struct Attempt {
    code: String,
    peak: u64,
    seconds: f64,
}

fn attempt(file: &Path, address_space: u64) -> Attempt {
    let start = Instant::now();
    let mut child = Command::new("prlimit")
        .arg(format!("--as={address_space}"))
        .arg("--core=0")
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", "hostile::hostile_attempt"])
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

/// Memory that the system does not give is an error like any other and does
/// not end the program.
#[test]
#[ignore = "needs prlimit"]
fn hostile_files_when_memory_is_short() {
    let mut files = mutants::bombs(&[511]);
    files.push(mutants::expensive((1 << 30) - 1));
    // An attachment that claims to be too large is refused before that.
    files.retain(|file| !file.name.ends_with("attachment"));
    for Mutant { name, data, .. } in files {
        let path = scratch_file("short-of-memory.kdbx");
        std::fs::write(&path, data).unwrap();
        assert_eq!(attempt(&path, 700 << 20).code, "out-of-memory", "{name}");
    }
}

/// Every file in a process of its own.
#[test]
#[ignore = "takes a minute; needs prlimit"]
fn hostile_files_in_processes_of_their_own() {
    let mut files = mutants::all();
    files.extend(mutants::bombs(&[100, 511, 1000, 3000]));
    let next = AtomicUsize::new(0);
    let attempts: Mutex<Vec<(usize, Attempt)>> = Mutex::default();
    std::thread::scope(|scope| {
        for _ in 0..WORKERS {
            scope.spawn(|| {
                let path: PathBuf = scratch_file("hostile.kdbx");
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(mutant) = files.get(index) else {
                        return;
                    };
                    std::fs::write(&path, &mutant.data).unwrap();
                    let attempt = attempt(&path, ADDRESS_SPACE);
                    attempts.lock().unwrap().push((index, attempt));
                }
            });
        }
    });
    let mut attempts = attempts.into_inner().unwrap();
    attempts.sort_by_key(|(index, _)| *index);
    let mut table: BTreeMap<&str, (usize, usize, u64, f64)> = BTreeMap::new();
    let mut codes: BTreeMap<&str, usize> = BTreeMap::new();
    let mut bad = Vec::new();
    let mut heavy = Vec::new();
    for (index, attempt) in &attempts {
        let Mutant { family, name, data } = &files[*index];
        let row = table.entry(family).or_default();
        row.0 += 1;
        row.1 += usize::from(attempt.code == "opened");
        row.2 = row.2.max(attempt.peak);
        row.3 = row.3.max(attempt.seconds);
        let code = attempt.code.split(' ').next().unwrap();
        *codes.entry(code).or_default() += 1;
        if code.chars().any(char::is_uppercase) {
            bad.push(format!("{family}, {name}: {}", attempt.code));
        }
        if attempt.peak >= 100 || attempt.seconds >= 2.0 {
            heavy.push((
                attempt.peak,
                format!(
                    "{family}, {name}, {} KiB: {}, {} MiB, {:.1} s",
                    data.len() / 1024,
                    attempt.code,
                    attempt.peak,
                    attempt.seconds
                ),
            ));
        }
    }
    println!("\n{} files: {codes:?}", attempts.len());
    println!("family: files, opened, largest memory, longest time");
    for (family, (files, opened, peak, seconds)) in table {
        println!("{family}: {files}, {opened}, {peak} MiB, {seconds:.2} s");
    }
    heavy.sort_by(|a, b| b.cmp(a));
    println!("the most expensive files:");
    for (_, line) in heavy.iter().take(25) {
        println!("  {line}");
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
