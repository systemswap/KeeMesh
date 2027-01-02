//! Two open databases with the same file, and a third program that does what it likes with
//! it. Whatever the order is, nobody loses anything, and everybody comes to rest.

use super::*;
use crate::jobs::Saved;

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

/// An open database whose jobs need not end at once.
struct Open {
    session: Session,
    ended: Vec<Saved>,
}

impl Open {
    fn new(path: &Path) -> Self {
        Self {
            session: open(path),
            ended: Vec::new(),
        }
    }

    fn start_save(&mut self) {
        if let Some(job) = self.session.save_job().unwrap() {
            self.ended.push(job.run().unwrap());
        }
    }

    fn start_look(&mut self) {
        let taken = self.session.take_in_job().unwrap().run().unwrap();
        self.ended.extend(taken);
    }

    /// The result of a job arrives, not always that of the first one.
    fn end_one(&mut self, numbers: &mut Numbers) {
        if !self.ended.is_empty() {
            let index = numbers.below(self.ended.len() as u64) as usize;
            let ended = self.ended.swap_remove(index);
            self.session.saved(ended);
        }
    }

    /// The user comes back to the window, and everything is saved. Returns how often the
    /// file was written.
    fn settle(&mut self) -> usize {
        for ended in std::mem::take(&mut self.ended) {
            self.session.saved(ended);
        }
        take_in(&mut self.session);
        let reports = save_all(&mut self.session);
        let written = reports
            .iter()
            .filter(|report| !matches!(report, SaveReport::Merged { .. }));
        written.count()
    }
}

/// Every title and every password that an entry has or has had.
fn everything(session: &Session) -> BTreeSet<String> {
    let database = &session.open.as_ref().unwrap().content.database;
    let mut found = BTreeSet::new();
    for entry in &database.root.entries {
        for version in entry.earlier_versions().iter().chain([&entry.current]) {
            found.insert(version.title().to_owned());
            let password = version.field("Password");
            found.extend(password.map(|it| it.value.expose().to_owned()));
        }
    }
    found
}

/// One more version of an entry. Every change has a second of its own: two of the same
/// second count as the same time in the file.
fn change_one(database: &mut Database, number: u64, seconds: i64) {
    let entries = &database.root.entries;
    if entries.is_empty() {
        return;
    }
    let index = number as usize % entries.len();
    let mut version = entries[index].current.clone();
    let uuid = version.uuid;
    version.set_field(
        "Password",
        format!("password {number}").as_str().into(),
        true,
    );
    let now = Time::from_seconds(Time::now().seconds() + seconds);
    edit::change_entry(database, uuid, version, now).unwrap();
}

fn run(seed: u64) -> usize {
    let (folder, path, session) = example();
    drop(session);
    let mut programs = [Open::new(&path), Open::new(&path)];
    let mut numbers = Numbers(seed);
    let mut old = fs::read(&path).unwrap();
    let mut expected = BTreeSet::new();
    let mut log = Vec::new();
    for step in 0..40 {
        let seconds = i64::try_from(step).unwrap();
        let which = numbers.below(2) as usize;
        let what = numbers.below(12);
        log.push((which, what));
        let program = &mut programs[which];
        match what {
            0 | 1 => add(&mut program.session, &format!("own {step}")),
            2 => {
                let change = |database: &mut Database, _| {
                    change_one(database, step, seconds);
                    Ok(())
                };
                program.session.change(change).unwrap();
            }
            3 | 4 => program.start_save(),
            5 => program.start_look(),
            6 | 7 => program.end_one(&mut numbers),
            8 if path.exists() => add_outside(&path, &format!("outside {step}")),
            9 if path.exists() => save_with_other_program(&path, PASSWORD, |database, _| {
                change_one(database, step, seconds);
            }),
            10 if step % 3 == 0 => fs::write(&path, &old).unwrap(),
            10 if path.exists() => old = fs::read(&path).unwrap(),
            11 if step % 4 == 0 && path.exists() => fs::remove_file(&path).unwrap(),
            _ => {}
        }
        // What one of them has had in memory is never lost again. What the other program
        // has written and taken back before anybody has seen it, is not ours.
        for program in &programs {
            expected.append(&mut everything(&program.session));
        }
    }
    if path.exists() {
        expected.append(&mut everything(&open(&path)));
    }
    let mut rounds = 0;
    loop {
        let written: usize = programs.iter_mut().map(Open::settle).sum();
        if written == 0 {
            break;
        }
        rounds += 1;
        assert!(rounds < 10, "seed {seed}: no end, {log:?}");
    }
    // Also what a job had read before it was gone from the file again.
    let found = everything(&open(&path));
    assert!(
        expected.is_subset(&found),
        "seed {seed}: {log:?}\n{expected:?}\n{found:?}"
    );
    for program in &programs {
        assert_eq!(program.session.path(), path, "seed {seed}: {log:?}");
        assert_eq!(everything(&program.session), found, "seed {seed}: {log:?}");
    }
    assert_eq!(folder.names(), ["example.kdbx"], "seed {seed}: {log:?}");
    rounds
}

#[test]
fn two_open_databases_come_to_rest() {
    let seeds = std::env::var("KEEMESH_TEST_SEEDS").ok();
    let seeds = seeds.and_then(|it| it.parse().ok()).unwrap_or(60);
    let rounds = (1..=seeds).map(|seed: u64| run(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15)));
    let most = rounds.max().unwrap();
    // The last one that had something new writes, and the other one has to write nothing.
    assert!(most <= 2, "{most}");
}
