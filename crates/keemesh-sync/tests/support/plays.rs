//! Runs many plays at the same time, and says what has happened in them.

use std::{
    collections::BTreeMap,
    ops::Range,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

/// How a play has ended.
pub(crate) struct Ended {
    /// One line for everything that has happened.
    pub(crate) trace: Vec<String>,
    /// What was wrong.
    pub(crate) result: Result<(), String>,
}

fn number(name: &str) -> Option<u64> {
    Some(std::env::var(name).ok()?.parse().expect("a number"))
}

/// The seeds of a test: from `KEEMESH_FIRST_SEED` on, as many as the variable
/// `count` says.
pub(crate) fn seeds(count: &str, usual: u64) -> Range<u64> {
    let first = number("KEEMESH_FIRST_SEED").unwrap_or(0);
    first..first + number(count).unwrap_or(usual)
}

/// How often things of the same kind have happened.
#[derive(Default)]
struct Tally(BTreeMap<String, u64>);

impl Tally {
    /// Adds a line, without the numbers in it.
    fn add(&mut self, line: &str) {
        let words = line.split_whitespace();
        let words = words.map(|word| word.trim_matches(|c: char| c.is_ascii_digit()));
        let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
        let line = words.join(" ");
        // The details in brackets are different every time.
        let end = line.find(['(', '{']).unwrap_or(line.len());
        let end = if line.contains("Err(") || line.contains(") [") {
            line.len()
        } else {
            end
        };
        let line: String = line[..end]
            .chars()
            .filter(|c| !c.is_ascii_digit())
            .collect();
        *self.0.entry(line).or_default() += 1;
    }

    fn print(&self, title: &str) {
        println!("{title}");
        for (line, count) in &self.0 {
            println!("{count:>9}  {line}");
        }
    }
}

/// Plays all seeds. If one of them fails, the test fails with the shortest play
/// in which something was wrong. A long run also tells what has happened how
/// often.
pub(crate) fn play_all(seeds: Range<u64>, play: impl Fn(u64) -> Ended + Sync) {
    let next = AtomicU64::new(seeds.start);
    let failures = Mutex::new(Vec::new());
    let events = Mutex::new(Tally::default());
    let is_long = seeds.end - seeds.start >= 10_000;
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                loop {
                    let seed = next.fetch_add(1, Ordering::Relaxed);
                    if seed >= seeds.end {
                        break;
                    }
                    let Ended { trace, result } = play(seed);
                    if is_long {
                        let mut events = events.lock().unwrap();
                        trace.iter().for_each(|line| events.add(line));
                    }
                    if let Err(problem) = result {
                        failures.lock().unwrap().push((seed, trace, problem));
                    }
                }
            });
        }
    });
    if is_long {
        events.into_inner().unwrap().print("What has happened:");
    }
    let mut failures = failures.into_inner().unwrap();
    failures.sort_by_key(|(_, trace, _)| trace.len());
    let Some((seed, trace, problem)) = failures.first() else {
        return;
    };
    println!("{}\nseed {seed}: {problem}", trace.join("\n"));
    let mut kinds = Tally::default();
    failures.iter().for_each(|(.., problem)| kinds.add(problem));
    kinds.print("What was wrong:");
    let all: Vec<u64> = failures.iter().map(|(seed, ..)| *seed).collect();
    let count = seeds.end - seeds.start;
    panic!("{} of {count} plays failed: {all:?}", all.len());
}
