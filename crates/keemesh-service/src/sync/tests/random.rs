//! Random plays with real folders (TEST-22): two or three devices change, save,
//! sync, lock and end, all at the same time. In the end nothing is missing, and
//! all have the same.
//!
//! What a play does follows from its number. How the devices get in each other's
//! way does not, so a failure comes with everything that has happened.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    io::ErrorKind,
    ops::Range,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use keemesh_core::{edit, model::Uuid};

use super::*;
use crate::SessionState;

/// SplitMix64: the same numbers in every run.
#[derive(Debug, Clone)]
struct Rng(u64);

impl Rng {
    fn number(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, end: u64) -> u64 {
        self.number() % end
    }

    fn one_of<T: Copy>(&mut self, all: &[T]) -> T {
        let place = self.below(u64::try_from(all.len()).unwrap());
        all[usize::try_from(place).unwrap()]
    }
}

/// What a user or somebody else does with a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Action {
    /// Adds an entry.
    Add,
    /// Changes an entry that others may change as well.
    Change,
    /// Saves.
    Save,
    /// Syncs.
    Sync,
    /// Syncs, and does something else in the meantime.
    SyncAndWork,
    /// Syncs while calls of the system fail.
    SyncWithErrors,
    /// Locks the database, and sends what is pending without the key.
    Lock,
    /// The same while calls of the system fail.
    LockWithErrors,
    /// Ends the program, with or without the last configuration.
    Restart,
    /// Another program changes the working copy.
    OtherProgram,
    /// Somebody puts back an older working copy while the database is open.
    OlderWhileOpen,
    /// The same while it is locked, and everything has arrived.
    OlderWhileLocked,
    /// Nothing, for a moment.
    Wait,
}

/// How often the actions come.
const ACTIONS: [(Action, usize); 13] = [
    (Action::Add, 4),
    (Action::Change, 5),
    (Action::Save, 4),
    (Action::Sync, 6),
    (Action::SyncAndWork, 5),
    (Action::SyncWithErrors, 4),
    (Action::Lock, 3),
    (Action::LockWithErrors, 2),
    (Action::Restart, 2),
    (Action::OtherProgram, 2),
    (Action::OlderWhileOpen, 1),
    (Action::OlderWhileLocked, 1),
    (Action::Wait, 1),
];

/// The way from a device to a target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Way {
    folder: &'static str,
    /// Another path to the same file.
    is_detour: bool,
    overwrites_directly: bool,
}

/// Everything that follows from the number of a play.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Script {
    /// For every device.
    ways: Vec<Vec<Way>>,
    /// With a number for everything else about an action.
    actions: Vec<Vec<(Action, u64)>>,
}

impl Script {
    fn new(number: u64) -> Self {
        let mut rng = Rng(number);
        let deck: Vec<Action> = ACTIONS
            .iter()
            .flat_map(|(action, times)| vec![*action; *times])
            .collect();
        let devices = 2 + rng.below(2);
        let has_two_targets = rng.below(2) == 0;
        let way = |rng: &mut Rng, folder| Way {
            folder,
            is_detour: rng.below(4) == 0,
            overwrites_directly: rng.below(6) == 0,
        };
        let ways = |device: u64, rng: &mut Rng| {
            let mut ways = vec![way(rng, "one")];
            // The first device reaches everything, so there is always a way from
            // one device to another one.
            if has_two_targets && (device == 0 || rng.below(2) == 0) {
                ways.push(way(rng, "two"));
            }
            if rng.below(4) == 0 {
                ways.push(way(rng, "one"));
            }
            ways
        };
        let ways = (0..devices).map(|device| ways(device, &mut rng)).collect();
        let mut actions = |_| {
            let count = 6 + rng.below(10);
            let actions = (0..count).map(|_| (rng.one_of(&deck), rng.number()));
            actions.collect()
        };
        Self {
            ways,
            actions: (0..devices).map(&mut actions).collect(),
        }
    }
}

/// Something that was entered. It has to be in the entry or in its history.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Fact {
    entry: Uuid,
    value: String,
}

const FIELD: &str = "Notes";

/// All values of every entry, and the present one of them.
fn facts(database: &Database) -> (BTreeSet<Fact>, BTreeMap<Uuid, String>) {
    let mut all = BTreeSet::new();
    let mut present = BTreeMap::new();
    for entry in database.entries() {
        for version in entry.earlier_versions().iter().chain([&entry.current]) {
            let field = version.field(FIELD).unwrap();
            let value = field.value.expose().to_owned();
            present.insert(entry.uuid(), value.clone());
            let entry = entry.uuid();
            all.insert(Fact { entry, value });
        }
    }
    (all, present)
}

fn enter(database: &mut Database, now: Time, value: &str) -> keemesh_core::Result<Fact> {
    let mut version = edit::new_entry(database)?;
    version.set_field("Title", value.into(), false);
    version.set_field(FIELD, value.into(), false);
    let top = database.root.uuid;
    let entry = edit::add_entry(database, top, version, now)?;
    let value = value.to_owned();
    Ok(Fact { entry, value })
}

type Log = Mutex<Vec<String>>;

/// A device with what is known about it.
struct Player<'l> {
    name: usize,
    device: Device,
    /// What the next start of the program finds.
    stored: Config,
    /// What was entered and is perhaps only in memory.
    unsaved: Vec<Fact>,
    saved: BTreeSet<Fact>,
    count: usize,
    /// An earlier working copy.
    older: Vec<u8>,
    log: &'l Log,
}

impl Player<'_> {
    fn log(&self, line: impl std::fmt::Display) {
        let line = format!("{}: {line}", self.name);
        self.log.lock().unwrap().push(line);
    }

    fn value(&mut self) -> String {
        self.count += 1;
        format!("{}-{}", self.name, self.count)
    }

    fn act(&mut self, action: Action, rng: &mut Rng) {
        self.log(format_args!("{action:?}"));
        match action {
            Action::Add => self.add(),
            Action::Change => self.change(rng),
            Action::Save => self.device.save(),
            Action::Sync => self.sync(|_, _| {}),
            Action::SyncAndWork => self.sync_and_work(rng),
            Action::SyncWithErrors => {
                self.device.watch = Some(errors(rng));
                self.sync(|_, _| {});
            }
            Action::Lock => self.lock(),
            Action::LockWithErrors => {
                self.device.save();
                self.device.watch = Some(errors(rng));
                self.lock();
            }
            Action::Restart => self.restart(),
            Action::OtherProgram => self.other_program(),
            Action::OlderWhileOpen => {
                fs::write(&self.device.path, &self.older).unwrap();
                self.sync_locally();
            }
            Action::OlderWhileLocked => self.put_back_while_locked(),
            Action::Wait => thread::sleep(Duration::from_millis(rng.below(1100))),
        }
        self.device.watch = None;
        assert_eq!(self.device.session.path(), self.device.path);
        if self.device.session.is_saved() {
            self.saved.extend(self.unsaved.drain(..));
            if rng.below(4) == 0 {
                self.older = fs::read(&self.device.path).unwrap();
            }
        }
        if rng.below(8) > 0 {
            self.stored = self.device.config.clone();
        }
    }

    fn add(&mut self) {
        let value = self.value();
        let mut fact = None;
        let enter = |database: &mut Database, now: Time| {
            fact = Some(enter(database, now, &value)?);
            Ok(())
        };
        self.device.session.change(enter).unwrap();
        self.unsaved.extend(fact);
    }

    fn change(&mut self, rng: &mut Rng) {
        let entries = self.device.session.database().unwrap().entries();
        let entries: Vec<Uuid> = entries.map(|entry| entry.uuid()).collect();
        if entries.is_empty() {
            return self.add();
        }
        let (entry, value) = (rng.one_of(&entries), self.value());
        let change = |database: &mut Database, now: Time| {
            let mut version = database.entry(entry).unwrap().current.clone();
            version.set_field(FIELD, value.as_str().into(), false);
            edit::change_entry(database, entry, version, now).map(|_| ())
        };
        self.device.session.change(change).unwrap();
        self.unsaved.push(Fact { entry, value });
    }

    fn sync(&mut self, act: impl FnMut(&mut Session, usize)) {
        let result = self.device.sync_while(act);
        match result {
            Some(result) => self.log_result(&result),
            None => self.log("  the sync was left"),
        }
        if self.device.session.state() == SessionState::Locked {
            self.device.unlock();
        }
    }

    fn log_result(&self, result: &SyncResult) {
        let codes = codes(result);
        let (problem, saved) = (&result.problem, &result.saved);
        self.log(format_args!("  {codes:?} {problem:?} {saved:?}"));
    }

    /// The working copy gets everything. How the targets stand is all the same.
    fn sync_locally(&mut self) {
        let result = self.device.sync();
        self.log_result(&result);
        assert_eq!(result.problem, None);
        assert!(self.device.session.is_saved());
    }

    fn sync_and_work(&mut self, rng: &mut Rng) {
        let values: Vec<String> = (0..20).map(|_| self.value()).collect();
        let mut entered = Vec::new();
        self.sync(|session, number| match rng.below(12) {
            0..4 => {
                let Some(value) = values.get(number) else {
                    return;
                };
                let enter = |database: &mut Database, now: Time| {
                    entered.push(enter(database, now, value)?);
                    Ok(())
                };
                // It can be locked.
                let _ = session.change(enter);
            }
            4..6 => {
                if let Ok(Some(job)) = session.save_job() {
                    session.saved(job.run().unwrap());
                }
            }
            6 => session.cancel_sync(),
            7 => {
                // Refused with unsaved changes.
                let _ = session.lock();
            }
            _ => {}
        });
        self.unsaved.extend(entered);
    }

    fn lock(&mut self) {
        self.device.save();
        self.device.session.lock().unwrap();
        let result = self.device.catch_up();
        self.log_result(&result);
        self.device.unlock();
    }

    fn restart(&mut self) {
        self.unsaved.clear();
        self.device.session = Session::new(self.device.path.clone());
        self.device.config = self.stored.clone();
        self.device.unlock();
    }

    fn other_program(&mut self) {
        let value = self.value();
        let mut fact = None;
        save_with_other_program(&self.device.path, PASSWORD, |database, now| {
            fact = Some(enter(database, now, &value).unwrap());
        });
        self.saved.extend(fact);
        self.sync_locally();
    }

    fn put_back_while_locked(&mut self) {
        self.sync_locally();
        if self.device.config.is_pending(&self.device.session) {
            return self.log("  not everything has arrived");
        }
        self.saved.extend(self.unsaved.drain(..));
        self.device.session.lock().unwrap();
        fs::write(&self.device.path, &self.older).unwrap();
        let result = self.device.catch_up();
        self.log_result(&result);
        self.device.unlock();
    }
}

/// Lets calls of the system fail now and then, or take longer.
fn errors(rng: &mut Rng) -> Arc<StepWatch> {
    let one_in = rng.one_of(&[3, 10, 40]);
    let rng = Mutex::new(Rng(rng.number()));
    Arc::new(move |_| {
        let mut rng = rng.lock().unwrap();
        if rng.below(one_in) == 0 {
            let kinds = [
                ErrorKind::StorageFull,
                ErrorKind::PermissionDenied,
                ErrorKind::Other,
            ];
            return Err(rng.one_of(&kinds).into());
        }
        let pause = rng.below(4);
        drop(rng);
        thread::sleep(Duration::from_micros(300 * pause));
        Ok(())
    })
}

/// Plays a script. Every device has a clock of its own, or the real one with
/// `with_breaks`.
fn play(script: &Script, seed: u64, with_breaks: bool, log: &Log) {
    let family = Family::new();
    create(&family.working_copy("first"));
    let mut players = Vec::new();
    for (name, (ways, actions)) in script.ways.iter().zip(&script.actions).enumerate() {
        let mut device = family.device(&format!("device {name}"), &[]);
        device.clock = (!with_breaks).then(breaks::Skipped::default);
        for way in ways {
            let detour = if way.is_detour { "one/../" } else { "" };
            let path = format!("{detour}{}/Shared.kdbx", way.folder);
            let id = device.add_target(&family.folder.path().join(path));
            let set = |target: &mut crate::config::Target| {
                target.overwrites_directly = way.overwrites_directly;
            };
            device.config.change_target(&device.path, id, set);
        }
        // Whoever overwrites a file directly can leave half of it.
        device.agreed.replace_unreadable = true;
        let player = Player {
            name,
            stored: device.config.clone(),
            unsaved: Vec::new(),
            saved: BTreeSet::new(),
            count: 0,
            older: fs::read(&device.path).unwrap(),
            log,
            device,
        };
        players.push((player, &actions[..]));
    }
    thread::scope(|scope| {
        let running = players.into_iter();
        let running = running.map(|player| scope.spawn(move || act_all(player)));
        let running: Vec<_> = running.collect();
        let players = running.into_iter().map(|it| match it.join() {
            Ok(player) => player,
            Err(panic) => resume_unwind(panic),
        });
        let players = players.collect();
        come_to_rest(players, &family, script, seed);
    });
}

fn act_all<'l>((mut player, actions): (Player<'l>, &[(Action, u64)])) -> Player<'l> {
    for (action, number) in actions {
        player.act(*action, &mut Rng(*number));
    }
    player
}

/// Nothing goes wrong any more, and nobody enters anything.
fn come_to_rest(mut players: Vec<Player<'_>>, family: &Family, script: &Script, seed: u64) {
    for player in &mut players {
        player.log("comes to rest");
        player.device.save();
        player.saved.extend(player.unsaved.drain(..));
    }
    let mut is_quiet = false;
    for _ in 0..6 {
        is_quiet = true;
        for player in &mut players {
            let result = player.device.sync_well();
            player.log_result(&result);
            is_quiet &= result.saved.is_none();
            is_quiet &= !result.targets.iter().any(|target| target.has_written);
        }
        if is_quiet {
            break;
        }
    }
    assert!(is_quiet, "somebody still writes");

    let entered = players.iter().flat_map(|player| player.saved.iter());
    let entered: BTreeSet<Fact> = entered.cloned().collect();
    let ways = script.ways.iter().flatten();
    let targets: BTreeSet<&str> = ways.map(|way| way.folder).collect();
    let targets = targets.into_iter().map(|folder| family.target(folder));
    let files = players.iter().map(|player| player.device.path.clone());
    let mut first = None;
    for path in files.chain(targets) {
        let session = crate::testing::open(&path);
        let (all, present) = facts(session.database().unwrap());
        let missing: Vec<_> = entered.difference(&all).collect();
        assert!(missing.is_empty(), "play {seed} lacks {missing:?}");
        let first = first.get_or_insert_with(|| (all.clone(), present.clone()));
        assert_eq!((&first.0, &first.1), (&all, &present), "play {seed}");
    }
}

/// The numbers of the plays: from `KEEMESH_FIRST_SEED` on, as many as
/// `KEEMESH_FOLDER_SEEDS` says.
fn seeds(usual: u64) -> Range<u64> {
    let number = |name: &str| Some(std::env::var(name).ok()?.parse().expect("a number"));
    let first = number("KEEMESH_FIRST_SEED").unwrap_or(0);
    first..first + number("KEEMESH_FOLDER_SEEDS").unwrap_or(usual)
}

/// Plays with these numbers, a few at the same time.
fn play_all(seeds: Range<u64>, with_breaks: bool) {
    let next = AtomicU64::new(seeds.start);
    let failures = Mutex::new(String::new());
    let play_some = || {
        loop {
            let seed = next.fetch_add(1, Ordering::Relaxed);
            if seed >= seeds.end {
                break;
            }
            let log = Log::default();
            let script = Script::new(seed);
            let play = AssertUnwindSafe(|| play(&script, seed, with_breaks, &log));
            if catch_unwind(play).is_err() {
                let log = log.into_inner().unwrap_or_else(|log| log.into_inner());
                let log = log.join("\n");
                let mut failures = failures.lock().unwrap();
                writeln!(failures, "play {seed}: {:?}\n{log}\n", script.ways).unwrap();
            }
        }
    };
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(play_some);
        }
    });
    let failures = failures.into_inner().unwrap();
    assert!(failures.is_empty(), "{failures}");
}

#[test]
fn nothing_is_lost_in_random_plays() {
    play_all(seeds(30), false);
}

/// With the breaks that the program makes. The clock of the test makes files
/// look older than they are.
#[test]
fn nothing_is_lost_in_plays_with_real_breaks() {
    play_all(1_000_000..1_000_004, true);
}

/// A test with the same input every time tests it once.
#[test]
fn every_play_is_another_one() {
    let scripts: Vec<Script> = seeds(30).map(Script::new).collect();
    let different: BTreeSet<&Script> = scripts.iter().collect();
    assert_eq!(different.len(), scripts.len());
    let actions: Vec<Action> = scripts
        .iter()
        .flat_map(|script| script.actions.iter().flatten())
        .map(|(action, _)| *action)
        .collect();
    for (action, _) in ACTIONS {
        let count = actions.iter().filter(|it| **it == action).count();
        assert!(count >= 3, "{action:?}: {count}");
    }
    // Two and three devices, one and two targets, and two to the same file.
    let has = |is_it: fn(&Script) -> bool| scripts.iter().filter(|it| is_it(it)).count() >= 3;
    let folders = |ways: &[Way]| ways.iter().map(|way| way.folder).collect::<BTreeSet<_>>();
    assert!(has(|script| script.ways.len() == 2) && has(|script| script.ways.len() == 3));
    let counts: BTreeSet<usize> = scripts
        .iter()
        .map(|it| folders(&it.ways[0]).len())
        .collect();
    assert_eq!(counts, BTreeSet::from([1, 2]));
    let is_twice = |ways: &Vec<Way>| folders(ways).len() < ways.len();
    let twice = scripts.iter().filter(|it| it.ways.iter().any(is_twice));
    assert!(twice.count() >= 3);
    let ways = scripts
        .iter()
        .flat_map(|script| script.ways.iter().flatten());
    let ways: BTreeSet<&Way> = ways.collect();
    assert_eq!(ways.len(), 8);
}
