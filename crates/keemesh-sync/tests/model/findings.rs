//! What the plays have found, and the end of every play: everybody syncs until nothing
//! happens any more, and then nothing may be missing.

use std::{
    collections::BTreeMap,
    fmt::Write as _,
    sync::{Arc, Mutex},
    thread,
};

use keemesh_core::model::{Database, Group, Uuid};
use keemesh_sync::status::{Problem, Status};

use crate::{
    book::{Book, Content, facts_in, settings},
    device::{Device, EVERYTHING},
    place::{Change, DATABASE, OnlyIf, World},
};

/// How often something has happened.
pub(crate) type Counts = BTreeMap<String, usize>;

/// Everything that is worth a line in the result.
#[derive(Debug, Default)]
pub(crate) struct Findings {
    pub(crate) runs: usize,
    /// What the user was asked or told although nobody had to, or what was lost: with the
    /// number of times and the first case.
    found: BTreeMap<String, (usize, String)>,
    pub(crate) counts: Counts,
}

impl Findings {
    pub(crate) fn add(&mut self, what: String, case: &str) {
        let found = self.found.entry(what).or_insert((0, String::new()));
        found.0 += 1;
        if found.1.is_empty() {
            case.clone_into(&mut found.1);
        }
    }

    pub(crate) fn join(&mut self, other: Self) {
        self.runs += other.runs;
        for (what, (count, case)) in other.found {
            let found = self.found.entry(what).or_insert((0, case));
            found.0 += count;
        }
        for (what, count) in other.counts {
            self.count(what, count);
        }
    }

    pub(crate) fn count(&mut self, what: impl Into<String>, times: usize) {
        *self.counts.entry(what.into()).or_insert(0) += times;
    }

    /// Prints the numbers, and writes the cases into the folder in the variable
    /// `KEEMESH_MODEL_FOLDER`. Nothing may be lost, and nothing else that `is_bad`.
    pub(crate) fn end(&self, name: &str, is_bad: impl Fn(&str) -> bool) {
        println!("{name}: {} runs, {:#?}", self.runs, self.counts);
        for (what, (count, _)) in &self.found {
            println!("{count:6} {what}");
        }
        if let Ok(folder) = std::env::var("KEEMESH_MODEL_FOLDER") {
            std::fs::write(format!("{folder}/{name}.txt"), self.text()).unwrap();
        }
        let is_lost = |what: &str| what.contains("LOST") || what.contains("UNREADABLE:");
        let found = self
            .found
            .keys()
            .filter(|what| is_lost(what) || is_bad(what));
        let found: Vec<_> = found.collect();
        assert!(found.is_empty(), "{found:#?}");
    }

    fn text(&self) -> String {
        let mut text = format!("{} runs\n{:#?}\n", self.runs, self.counts);
        for (what, (count, case)) in &self.found {
            write!(text, "\n{count} times: {what}\n  first: {case}\n").unwrap();
        }
        text
    }
}

/// Does all this work in a few threads and puts together what was found.
pub(crate) fn share_out<T: Send>(
    tasks: impl IntoIterator<Item = T>,
    work: impl Fn(T, &mut Findings) + Sync,
) -> Findings {
    const THREADS: usize = 4;
    let tasks: Mutex<Vec<T>> = Mutex::new(tasks.into_iter().collect());
    let all = Mutex::new(Findings::default());
    thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| {
                let mut findings = Findings::default();
                while let Some(task) = { tasks.lock().unwrap().pop() } {
                    work(task, &mut findings);
                }
                all.lock().unwrap().join(findings);
            });
        }
    });
    all.into_inner().unwrap()
}

/// A number from the environment, for longer runs than the usual one.
pub(crate) fn number(name: &str) -> Option<u64> {
    std::env::var(name).ok()?.parse().ok()
}

/// Random plays: `count` of them, unless the environment wants others.
pub(crate) fn seeds(count: u64) -> std::ops::Range<u64> {
    let first = number("KEEMESH_FIRST_SEED").unwrap_or(0);
    first..first + number("KEEMESH_SEEDS").unwrap_or(count)
}

/// Whether everything is to be gone through and not only a part of it. That takes an
/// hour.
pub(crate) fn is_complete() -> bool {
    std::env::var_os("KEEMESH_MODEL_LONG").is_some()
}

/// The file with which everything begins.
pub(crate) fn empty_file() -> Vec<u8> {
    let root = Group::with_uuid(Uuid::from_bytes([9; 16]));
    let content = Content {
        database: Database::new(root),
        settings: settings(),
    };
    content.to_file()
}

pub(crate) fn pass(world: &Mutex<World>, time: i64) {
    world.lock().unwrap().now += time;
}

/// The database, put there by something else.
pub(crate) fn put(world: &Mutex<World>, place: usize, content: Vec<u8>) {
    let mut world = world.lock().unwrap();
    let now = world.now;
    let change = Change::Write {
        name: DATABASE.to_owned(),
        content: Arc::new(content),
        only_if: OnlyIf::Nothing,
    };
    world.places[place].change(change, usize::MAX, now).unwrap();
}

/// How often the database at any place has become another one.
pub(crate) fn changes(world: &Mutex<World>) -> usize {
    let world = world.lock().unwrap();
    world.places.iter().map(|it| it.replacements.len()).sum()
}

/// Lets everybody sync until nothing happens any more. Returns what was asked and what
/// is missing.
pub(crate) fn rest(world: &Arc<Mutex<World>>, devices: &mut [Device], book: &Book) -> Vec<String> {
    let mut found = Vec::new();
    world.lock().unwrap().deliver();
    for round in 0..8 {
        pass(world, 3_600_000);
        let before = changes(world);
        let mut is_synced = true;
        for device in devices.iter_mut() {
            let mut end = device.sync();
            for place in 0..device.places.len() {
                let status = end.status.as_ref().unwrap()[place].clone();
                if !matches!(status, Status::Synced | Status::NotReachable) {
                    let who = device.number;
                    found.push(format!("round {round}: device {who} ends with {status:?}"));
                }
                if let Status::Missing | Status::Failed(Problem::Unreadable(_)) = status {
                    // The user says yes.
                    end = device.sync_with(EVERYTHING, None);
                }
                is_synced &= end.status.as_ref().unwrap()[place] == Status::Synced;
            }
        }
        if before == changes(world) && is_synced {
            check_end(world, devices, book, &mut found);
            return found;
        }
    }
    found.push("LOST: it does not come to rest".to_owned());
    check_end(world, devices, book, &mut found);
    found
}

fn check_end(world: &Arc<Mutex<World>>, devices: &[Device], book: &Book, found: &mut Vec<String>) {
    let world = world.lock().unwrap();
    for (number, place) in world.places.iter().enumerate() {
        match place.database().and_then(|file| facts_in(&file.content)) {
            None => found.push(format!("UNREADABLE: place {number}")),
            Some(facts) => {
                let missing = book.missing_in(&facts);
                if !missing.is_empty() {
                    found.push(format!("LOST: place {number} lacks {missing:?}"));
                }
            }
        }
    }
    for device in devices {
        let missing = book.missing_in(&device.facts());
        if !missing.is_empty() {
            found.push(format!("LOST: device {} lacks {missing:?}", device.number));
        }
    }
}

/// Whether a device has replaced a file without having what was in it.
pub(crate) fn unseen(world: &Mutex<World>) -> Vec<String> {
    let mut found = Vec::new();
    for place in &world.lock().unwrap().places {
        for it in &place.replacements {
            let facts_of = |file: &Option<Arc<Vec<u8>>>| file.as_ref().and_then(|it| facts_in(it));
            let Some(before) = facts_of(&it.before) else {
                continue;
            };
            let own = facts_of(&it.sent).unwrap_or_default();
            let mut missing: Vec<_> = before.difference(&own).collect();
            missing.sort();
            if let Some(first) = missing.first() {
                let by = it.by;
                found.push(format!(
                    "OVERWRITTEN: device {by} had never seen {:?}",
                    first.text
                ));
            }
        }
    }
    found
}
