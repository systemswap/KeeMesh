//! The world in which the devices and the targets are, and whose turn it is.
//!
//! Every device has a thread of its own, but only one of them does something at
//! a time. Before each step the random numbers decide who is next, so another
//! device can get in between everywhere, and the same seed always gives the same
//! play.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use keemesh_core::model::Database;
use keemesh_sync::target::TargetError;

use crate::{
    connection::{Call, Rates, Scripted},
    contents::Ledger,
    format::{Content, Format},
    other_program::OtherProgram,
    server::{DATABASE, Late, Request, Sender, Server},
    support::rng::Rng,
};

/// The time at which everything begins, in milliseconds since 1970.
pub(crate) const START: i64 = 1_800_000_000_000;

/// What a device has, for the judge and the list of contents.
pub(crate) struct Holding {
    pub(crate) memory: Arc<Content>,
    /// The content of the working copy.
    pub(crate) disk: Arc<Content>,
    /// Every working copy that there ever was.
    pub(crate) files: Vec<Vec<u8>>,
}

pub(crate) struct World {
    pub(crate) now: i64,
    pub(crate) step: u64,
    pub(crate) rng: Rng,
    pub(crate) servers: Vec<Server>,
    pub(crate) other_program: Option<OtherProgram>,
    pub(crate) holdings: Vec<Holding>,
    pub(crate) ledger: Ledger,
    pub(crate) format: Arc<dyn Format>,
    pub(crate) rates: Rates,
    pub(crate) script: Vec<Scripted>,
    /// The longest usual time for one step in milliseconds.
    pub(crate) pace: i64,
    /// The calls to targets, with the number of the target.
    pub(crate) calls: Vec<(usize, Call)>,
    /// The devices that have just looked at the time before they rename a file.
    /// The request follows at once, so nothing that takes long happens then.
    pub(crate) is_renaming: Vec<bool>,
    /// How many files were damaged on their way.
    pub(crate) damages: u64,
    /// Whether a working copy was thrown away in a world in which a version at a
    /// target can get lost. Then nothing is sure to be anywhere.
    pub(crate) is_ledger_void: bool,
    /// The step in which each device has begun its last sync.
    pub(crate) sync_began: Vec<u64>,
    /// The devices that were told something wrong in their present sync.
    pub(crate) is_lied_to: Vec<bool>,
    pub(crate) failure: Option<String>,
    pub(crate) trace: Vec<String>,
    /// Whose turn it is. `None` if there is only one thread.
    turn: Option<usize>,
    /// The devices that still do something.
    running: Vec<bool>,
}

impl World {
    pub(crate) fn new(rng: Rng, format: Arc<dyn Format>, servers: Vec<Server>) -> Self {
        Self {
            now: START,
            step: 0,
            rng,
            servers,
            other_program: None,
            holdings: Vec::new(),
            ledger: Ledger::default(),
            format,
            rates: Rates::default(),
            script: Vec::new(),
            pace: 0,
            calls: Vec::new(),
            is_renaming: Vec::new(),
            damages: 0,
            is_ledger_void: false,
            sync_began: Vec::new(),
            is_lied_to: Vec::new(),
            failure: None,
            trace: Vec::new(),
            turn: None,
            running: Vec::new(),
        }
    }

    pub(crate) fn note(&mut self, text: impl FnOnce() -> String) {
        let line = format!("{:>5} {:>7} {}", self.step, self.now - START, text());
        self.trace.push(line);
    }

    /// Notes that something is wrong. The first problem counts, and everything
    /// stops.
    pub(crate) fn fail(&mut self, problem: String) {
        self.note(|| format!("FAILED: {problem}"));
        self.failure.get_or_insert(problem);
    }

    /// Lets a long time pass, unless that is impossible at this moment.
    pub(crate) fn wait_long(&mut self, milliseconds: i64) {
        if !self.is_renaming.contains(&true) {
            self.now += milliseconds;
            self.let_late_requests_happen();
        }
    }

    fn begin(&mut self) {
        self.step += 1;
        if self.pace > 0 {
            let end = match self.rng.below(40) {
                0 => 30 * self.pace,
                1..10 => 1 + self.pace / 30,
                _ => self.pace,
            };
            self.now += self.rng.milliseconds(end);
        }
        self.let_late_requests_happen();
    }

    pub(crate) fn let_late_requests_happen(&mut self) {
        for server in 0..self.servers.len() {
            let now = self.now;
            let late = self.servers[server]
                .late
                .extract_if(.., |late| late.due <= now);
            let mut late: Vec<Late> = late.collect();
            late.sort_by_key(|late| late.due);
            for late in late {
                self.note(|| format!("late at target {server}: {}", name_of(&late.request)));
                self.judge_late_request(server, &late);
                // Nobody hears the answer.
                let _ = self.request_at(late.due, server, late.request, late.sender);
            }
        }
    }

    /// Carries out a request at a target and judges what it has replaced.
    pub(crate) fn request(
        &mut self,
        server: usize,
        request: Request,
        sender: Sender,
    ) -> Result<(), TargetError> {
        self.request_at(self.now, server, request, sender)
    }

    fn request_at(
        &mut self,
        time: i64,
        server: usize,
        request: Request,
        sender: Sender,
    ) -> Result<(), TargetError> {
        let step = self.step;
        self.judge_removal(server, &request, sender);
        let is_renaming = matches!(request, Request::Rename { .. });
        let old = self.servers[server].carry_out(request, time, step)?;
        if let Some(old) = old {
            self.judge_replacement(server, &old, sender, is_renaming);
        }
        Ok(())
    }

    /// The databases of all files at the targets, also of those that were set
    /// aside.
    fn at_targets(&self) -> Vec<Arc<Content>> {
        let files = self.servers.iter().flat_map(|server| server.files.values());
        files
            .filter_map(|file| self.format.read(&file.content).ok())
            .collect()
    }

    /// Forgets everything that only this device had, because its working copy is
    /// thrown away.
    pub(crate) fn forget_what_only(&mut self, device: usize) {
        let mut all = self.at_targets();
        for (number, holding) in self.holdings.iter().enumerate() {
            if number != device {
                all.extend([Arc::clone(&holding.memory), Arc::clone(&holding.disk)]);
            }
        }
        let databases = all.iter().map(|content| -> &Database { &content.database });
        self.ledger.keep_only(databases);
    }

    fn pass_the_turn(&mut self) {
        let Some(turn) = self.turn else {
            return;
        };
        let is_running = |device: &usize| self.running[*device];
        let running: Vec<usize> = (0..self.running.len()).filter(is_running).collect();
        if running.is_empty() || (self.running[turn] && self.rng.below(10) < 6) {
            return;
        }
        self.turn = Some(self.rng.one_of(&running));
    }
}

pub(crate) fn name_of(request: &Request) -> String {
    let short = |name: &str| {
        if name == DATABASE {
            "database"
        } else {
            "temporary"
        }
        .to_owned()
    };
    match request {
        Request::Write { name, .. } => format!("write {}", short(name)),
        Request::Rename { from, to, .. } => format!("rename {} to {}", short(from), short(to)),
        Request::Delete { name } => format!("delete {}", short(name)),
    }
}

pub(crate) struct Stage {
    world: Mutex<World>,
    turns: Vec<Condvar>,
}

impl Stage {
    pub(crate) fn new(world: World, devices: usize) -> Self {
        Self {
            world: Mutex::new(world),
            turns: (0..devices).map(|_| Condvar::new()).collect(),
        }
    }

    /// The world outside of the play.
    pub(crate) fn world(&self) -> MutexGuard<'_, World> {
        self.world
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Everybody does something from now on, one step at a time.
    pub(crate) fn begin(&self) {
        let mut world = self.world();
        world.running = vec![true; self.turns.len()];
        world.turn = Some(world.rng.below(self.turns.len()));
    }

    /// From now on there is one thread, which plays all devices.
    pub(crate) fn end(&self) {
        self.world().turn = None;
    }

    /// Waits for the turn of a device and does one step. `None` if the play is
    /// over because something went wrong.
    pub(crate) fn step<R>(&self, device: usize, act: impl FnOnce(&mut World) -> R) -> Option<R> {
        let mut world = self.wait_for_turn(device);
        if world.failure.is_some() {
            return None;
        }
        world.begin();
        let result = act(&mut world);
        self.hand_over(world);
        Some(result)
    }

    fn wait_for_turn(&self, device: usize) -> MutexGuard<'_, World> {
        let mut world = self.world();
        while world.failure.is_none() && world.turn.is_some_and(|turn| turn != device) {
            let result = self.turns[device].wait(world);
            world = result.unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        world
    }

    /// The device does nothing any more. A message says why if it did not end as
    /// it should.
    ///
    /// This is a step like all others. Otherwise a play would not be the same
    /// every time.
    pub(crate) fn leave(&self, device: usize, problem: Option<String>) {
        let mut world = self.wait_for_turn(device);
        if let Some(problem) = problem {
            world.fail(problem);
        }
        world.running[device] = false;
        world.is_renaming[device] = false;
        self.hand_over(world);
    }

    fn hand_over(&self, mut world: MutexGuard<'_, World>) {
        world.pass_the_turn();
        if world.failure.is_some() {
            self.turns.iter().for_each(Condvar::notify_all);
        } else if let Some(turn) = world.turn {
            self.turns[turn].notify_one();
        }
    }
}
