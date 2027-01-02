//! Other programs change the local and the central file in any order while the user works,
//! locks, closes and comes back (DB-09, SYNC-25, SEC-03). Nothing that the user has entered
//! or that the program has shown is ever missing afterwards.

use std::{collections::BTreeSet, fs, path::PathBuf, time::Duration};

use slint::{ComponentHandle, platform::Key};

use super::{
    bench::{Bench, LONG, open_on_shelf, start_again},
    central::{AFTER_A_SAVE, create_central, state},
    sample,
};
use crate::generated::{Command, Commands, Page, Preferences, Question, Shell};

/// A simple series of numbers, so that a failure can be repeated.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }
}

struct Play {
    bench: Bench,
    local: PathBuf,
    central: PathBuf,
    expected: BTreeSet<String>,
    /// What is in the editor.
    begun: Option<String>,
    log: Vec<String>,
}

impl Play {
    fn new() -> Self {
        let (bench, local) = open_on_shelf(Vec::new());
        let shared = bench.folder.path().join("shared");
        fs::create_dir(&shared).unwrap();
        let central = shared.join("Family.kdbx");
        create_central(&bench, &central);
        assert_eq!(state(&bench), "synced");
        bench.press("Done");
        Self {
            bench,
            local,
            central,
            expected: BTreeSet::new(),
            begun: None,
            log: Vec::new(),
        }
    }

    /// The user can do something with the database.
    fn is_open(&self) -> bool {
        self.bench.question() == Question::None
            && self.bench.window.global::<Shell>().get_page() == Page::Main
    }

    /// Whoever is asked wants to keep everything.
    fn answer(&self) {
        for _ in 0..5 {
            if self.bench.question() == Question::None {
                return;
            }
            self.bench.key(Key::Return);
            self.bench.settle();
        }
        panic!(
            "{:?} again and again: {:?}",
            self.bench.question(),
            self.log
        );
    }

    fn settle(&mut self) {
        self.bench.settle();
        self.answer();
        if self.begun.is_some() && self.bench.page() != Page::EntryEditor {
            self.expected.extend(self.begun.take());
        }
    }

    fn come_back(&mut self) {
        self.bench.pass(10);
        self.bench.window.global::<Shell>().invoke_activity();
        self.settle();
    }

    /// Goes to the database, wherever the user is.
    fn open(&mut self) {
        self.settle();
        match self.bench.page() {
            Page::Main => {}
            Page::EntryEditor => {
                self.bench.press("Save");
                self.settle();
            }
            Page::Unlock => self.bench.unlock(),
            _ => {
                let path = self.local.clone();
                self.bench.desk.borrow_mut().open_at_start(path);
                self.settle();
                if self.bench.page() == Page::Unlock {
                    self.bench.unlock();
                }
            }
        }
        self.settle();
    }

    /// Lets the jobs go on for a while, and perhaps not to their end.
    fn go_on(&self, numbers: &mut Numbers) {
        for _ in 0..numbers.below(12) {
            self.bench.window.invoke_job_ended();
            std::thread::sleep(Duration::from_millis(numbers.below(4)));
        }
    }

    fn act(&mut self, number: u64, numbers: &mut Numbers) {
        let what = numbers.below(14);
        self.log.push(format!("{number}: {what}"));
        match what {
            0 | 1 if self.is_open() => {
                let title = format!("own {number}");
                self.bench.add_entry(&title);
                self.expected.insert(title);
            }
            2 if self.is_open() => {
                let title = format!("begun {number}");
                self.bench.press("New entry");
                self.bench.type_text(&title);
                self.begun = Some(title);
            }
            3 | 4 if self.local.exists() => {
                let title = format!("outside {number}");
                sample::add_outside(&self.local, &title);
                self.expected.insert(title);
            }
            5 | 6 => {
                let title = format!("central {number}");
                sample::add_outside(&self.central, &title);
                self.expected.insert(title);
            }
            7 => self.come_back(),
            8 => self.bench.pass(AFTER_A_SAVE),
            9 => {
                let lock = self.bench.window.global::<Commands>();
                lock.invoke_run(Command::Lock);
            }
            10 if self.bench.page() == Page::Main => self.bench.run(Command::CloseTab),
            11 => self.bench.pass(LONG),
            12 => {
                let preferences = self.bench.window.global::<Preferences>();
                preferences.invoke_set_save_automatically(numbers.below(2) == 0);
            }
            13 if self.local.exists() => {
                // An old file comes back, after the program has seen the present one.
                let old = fs::read(&self.local).unwrap();
                self.open();
                self.come_back();
                self.come_back();
                fs::write(&self.local, old).unwrap();
            }
            _ => self.open(),
        }
    }

    fn end(mut self, seed: u64) {
        let preferences = self.bench.window.global::<Preferences>();
        preferences.invoke_set_save_automatically(true);
        self.open();
        self.come_back();
        for _ in 0..3 {
            self.bench.wait(AFTER_A_SAVE);
            self.settle();
        }
        self.bench.run(Command::DatabaseSettings);
        self.bench.press("Sync now");
        self.settle();
        assert_eq!(state(&self.bench), "synced", "seed {seed}: {:?}", self.log);
        for path in [&self.local, &self.central] {
            let found: BTreeSet<String> = sample::titles_in(path).into_iter().collect();
            assert_eq!(found, self.expected, "seed {seed}: {:?}", self.log);
        }
        let shelf = fs::read_dir(self.local.parent().unwrap()).unwrap();
        assert_eq!(shelf.count(), 1, "seed {seed}: {:?}", self.log);
        // The next start of the program finds the same.
        let (folder, local) = (self.bench.folder.clone(), self.local.clone());
        let expected = self.expected.clone();
        drop(self);
        start_again(&folder, move |bench| {
            bench.desk.borrow_mut().open_at_start(local.clone());
            bench.settle();
            bench.unlock();
            bench.wait(AFTER_A_SAVE);
            let found: BTreeSet<String> = sample::titles_in(&local).into_iter().collect();
            assert_eq!(found, expected);
        });
    }
}

#[test]
fn nothing_is_lost_in_any_order() {
    let seeds = std::env::var("KEEMESH_TEST_SEEDS").ok();
    let seeds = seeds.and_then(|it| it.parse().ok()).unwrap_or(3);
    for seed in 1..=seeds {
        // Slint knows one platform for each thread.
        let run = move || {
            let mut numbers = Numbers(u64::wrapping_mul(seed, 0x9E37_79B9_7F4A_7C15));
            let mut play = Play::new();
            for number in 0..20 {
                play.act(number, &mut numbers);
                play.go_on(&mut numbers);
                if numbers.below(3) == 0 {
                    play.settle();
                }
            }
            play.end(seed);
        };
        if let Err(panic) = std::thread::spawn(run).join() {
            std::panic::resume_unwind(panic);
        }
    }
}
