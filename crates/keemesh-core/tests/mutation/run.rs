//! Runs the damaged files: a few in every test run, and as many as there is
//! time for in processes of their own.

use std::{
    collections::BTreeMap,
    io::{Seek, Write},
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use crate::{
    guard::{FILE_VARIABLE, attempt, report},
    journey, key_files,
    maker::Maker,
    parts::FAMILIES,
    support::scratch_file,
};

/// Seconds that the long run takes.
const SECONDS: &str = "KEEMESH_MUTATION_SECONDS";

/// The number of the first file of the long run. Every number stands for the
/// same file in every run.
const FIRST: &str = "KEEMESH_MUTATION_FIRST";

const KEY_FILE: &str = "key-file";

/// All kinds of damage.
fn families() -> Vec<&'static str> {
    let families = FAMILIES.iter().map(|(name, _)| *name);
    families.chain([KEY_FILE]).collect()
}

/// Makes the file with this number and does everything with it. The file is
/// also written to `copy`, to look at it.
fn try_file(family: &str, seed: u64, copy: Option<&Path>) -> &'static str {
    let mut dice = Maker::new(seed.wrapping_mul(0x0123_4567_89AB_CDEF), true);
    if family == KEY_FILE {
        return key_files::go(&mut dice);
    }
    let make = FAMILIES.iter().find(|(name, _)| *name == family);
    let case = make.expect("a kind of damage").1(&mut dice);
    if let Some(path) = copy {
        std::fs::write(path, &case.data).unwrap();
    }
    journey::go(&case, &mut dice)
}

/// Names the file if one of the rules does not hold.
struct Note<'a>(&'a str, u64);

impl Drop for Note<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("file {} {}", self.0, self.1);
        }
    }
}

#[test]
fn damaged_parts_are_errors_or_databases() {
    let codes: Mutex<BTreeMap<String, usize>> = Mutex::default();
    std::thread::scope(|scope| {
        for family in families() {
            let codes = &codes;
            scope.spawn(move || {
                for seed in 0..150 {
                    let _note = Note(family, seed);
                    let code = format!("{family}: {}", try_file(family, seed, None));
                    *codes.lock().unwrap().entry(code).or_default() += 1;
                }
            });
        }
    });
    // Enough of them get so far that everything is tried.
    let codes = codes.into_inner().unwrap();
    for family in [
        "proven-header",
        "inner-header",
        "compressed",
        "document",
        "tree",
        "values",
    ] {
        let opened = codes.get(&format!("{family}: opened")).copied();
        assert!(opened >= Some(20), "{family}: {codes:#?}");
    }
}

/// Address space of a child process.
const ADDRESS_SPACE: u64 = 2 << 30;
const ATTEMPT: &str = "run::attempt_some_files";
/// Files for one process. They have to be done long before the time limit.
const BATCH: u64 = 1000;
const BATCH_TIME: Duration = Duration::from_secs(6);

/// The child process: tries files one after the other. The file with its
/// orders contains the kind of damage, the first number and how many. To see
/// what is wrong with a single one, which is also written to `orders.kdbx`:
///
/// ```text
/// echo "tree 1234 1" > orders
/// KEEMESH_TEST_FILE=$PWD/orders cargo test -p keemesh-core --test mutation \
///     -- --ignored --nocapture attempt_some_files
/// ```
#[test]
#[ignore = "started by another test"]
fn attempt_some_files() {
    let Some(path) = std::env::var_os(FILE_VARIABLE) else {
        return;
    };
    let orders = std::fs::read_to_string(&path).unwrap();
    let parts: Vec<&str> = orders.split_whitespace().collect();
    let [family, first, count] = parts[..] else {
        panic!("{orders}");
    };
    let (first, count): (u64, u64) = (first.parse().unwrap(), count.parse().unwrap());
    let mut current = std::fs::File::create(Path::new(&path).with_extension("current")).unwrap();
    let mut codes: BTreeMap<&str, usize> = BTreeMap::new();
    let mut slowest = (Duration::ZERO, 0);
    let start = Instant::now();
    let mut seed = first;
    while seed < first + count && start.elapsed() < BATCH_TIME {
        // Stays behind if this file ends the process.
        current.rewind().unwrap();
        write!(current, "{seed:020}").unwrap();
        let begin = Instant::now();
        let _note = Note(family, seed);
        let copy = (count == 1).then(|| Path::new(&path).with_extension("kdbx"));
        *codes
            .entry(try_file(family, seed, copy.as_deref()))
            .or_default() += 1;
        slowest = slowest.max((begin.elapsed(), seed));
        seed += 1;
    }
    let mut result = format!("{} {} {}\n", seed - first, slowest.0.as_millis(), slowest.1);
    for (code, count) in codes {
        result.push_str(&format!("{count} {code}\n"));
    }
    std::fs::write(Path::new(&path).with_extension("result"), result).unwrap();
    report("done");
}

/// What was seen of a kind of damage.
#[derive(Default)]
struct Row {
    files: u64,
    /// The largest memory of a process, in MiB.
    peak: u64,
    /// The longest time of a file, in milliseconds, and its number.
    slowest: (u64, u64),
    codes: BTreeMap<String, u64>,
}

impl Row {
    fn add(&mut self, result: &str, peak: u64) -> u64 {
        let mut lines = result.lines();
        let first = lines.next().unwrap().split(' ');
        let first: Vec<u64> = first.map(|number| number.parse().unwrap()).collect();
        self.files += first[0];
        self.slowest = self.slowest.max((first[1], first[2]));
        self.peak = self.peak.max(peak);
        for line in lines {
            let (count, code) = line.split_once(' ').unwrap();
            *self.codes.entry(code.into()).or_default() += count.parse::<u64>().unwrap();
        }
        first[0]
    }
}

fn variable(name: &str, default: u64) -> u64 {
    std::env::var(name).map_or(default, |text| text.parse().expect("a number"))
}

/// As many files as there is time for. A file that ends its process, waits
/// for ever or takes too much memory is written down, and the run goes on.
#[test]
#[ignore = "takes as long as it is told to; needs prlimit and an optimised build"]
fn a_long_run() {
    let end = Instant::now() + Duration::from_secs(variable(SECONDS, 60));
    let first = variable(FIRST, 1000);
    let families = families();
    let next = AtomicU64::new(0);
    let rows: Mutex<BTreeMap<&str, Row>> = Mutex::default();
    let findings: Mutex<Vec<String>> = Mutex::default();
    let workers = std::thread::available_parallelism().map_or(4, |count| count.get().min(16));
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                let orders = scratch_file("orders");
                while Instant::now() < end && findings.lock().unwrap().len() < 50 {
                    let turn = next.fetch_add(1, Ordering::Relaxed);
                    let count = u64::try_from(families.len()).unwrap();
                    let family = families[usize::try_from(turn % count).unwrap()];
                    let begin = first + turn / count * BATCH;
                    let mut seed = begin;
                    while seed < begin + BATCH && Instant::now() < end {
                        let left = begin + BATCH - seed;
                        std::fs::write(&orders, format!("{family} {seed} {left}")).unwrap();
                        let attempt = attempt(ATTEMPT, &orders, ADDRESS_SPACE);
                        if attempt.code == "done" {
                            let result = orders.with_extension("result");
                            let result = std::fs::read_to_string(result).unwrap();
                            let mut rows = rows.lock().unwrap();
                            seed += rows.entry(family).or_default().add(&result, attempt.peak);
                        } else {
                            let current = orders.with_extension("current");
                            let current = std::fs::read_to_string(current).unwrap();
                            let finding = format!("{family} {current}: {}", attempt.code);
                            println!("{finding}");
                            findings.lock().unwrap().push(finding);
                            seed = current.trim().parse::<u64>().unwrap() + 1;
                        }
                    }
                }
            });
        }
    });
    println!("\nkind: files, opened, largest memory, longest time (its number)");
    let mut total = 0;
    for (family, row) in rows.into_inner().unwrap() {
        total += row.files;
        println!(
            "{family}: {}, {}, {} MiB, {} ms ({})",
            row.files,
            row.codes.get("opened").copied().unwrap_or_default(),
            row.peak,
            row.slowest.0,
            row.slowest.1
        );
        println!("    {:?}", row.codes);
    }
    println!("{total} files, {workers} processes at a time");
    let findings = findings.into_inner().unwrap();
    assert!(findings.is_empty(), "{} findings", findings.len());
}
