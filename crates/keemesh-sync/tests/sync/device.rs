//! A device: the program with its open database, its working copy and its
//! configuration.

use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    sync::Arc,
    time::Duration,
};

use keemesh_core::{
    crypto::Progress,
    model::{Database, Time},
};
use keemesh_sync::{
    decide::Agreed,
    fingerprint::{Checksum, Known, SaveMark},
    local::{Adopted, Local, Opened, Revision, Saved, WorkingCopy, WorkingCopyFailed},
    procedure::{Job, LockedCopy, Outcome, Report, send_while_locked, sync},
    status::Status,
    target::{Control, Moment, Target},
};

use crate::{
    connection::{self, Connection, Link},
    contents::Ledger,
    format::{Content, Format},
    network,
    server::moment,
    stage::{Holding, START, Stage, World},
    support::rng::Rng,
};

/// The largest file that is loaded.
pub(crate) const LIMIT: u64 = 1 << 20;

/// What is in the memory of the running program and on the medium.
pub(crate) struct State {
    pub(crate) memory: Content,
    pub(crate) revision: u64,
    pub(crate) saved_revision: u64,
    /// The working copy that the program has read or written last.
    pub(crate) last_seen: Checksum,
    /// What was entered and is not in the working copy yet.
    pub(crate) not_saved: Ledger,

    pub(crate) disk: Vec<u8>,
    /// What it remembers of every target.
    pub(crate) config: Vec<Known>,
    pub(crate) old_configs: Vec<Vec<Known>>,
    /// The saves since the start of the last sync: the file before and the one
    /// after.
    saves: Vec<(Checksum, Checksum)>,
    /// How the last sync has ended.
    pub(crate) status: Vec<Status>,
}

pub(crate) struct Device {
    pub(crate) number: usize,
    pub(crate) stage: Arc<Stage>,
    pub(crate) format: Arc<dyn Format>,
    pub(crate) links: Vec<Link>,
    /// The difference of its clock to the real time in milliseconds.
    pub(crate) offset: i64,
    pub(crate) rng: RefCell<Rng>,
    pub(crate) state: RefCell<State>,
    /// The real time at its last step.
    now: Cell<i64>,
    /// The steps until the program ends by accident.
    pub(crate) ends_in: Cell<Option<u32>>,
    pub(crate) has_ended: Cell<bool>,
    /// How often the user changes something during a sync, in a thousand calls.
    pub(crate) edits: Cell<usize>,
    /// How often the device falls asleep during a sync, in a thousand calls.
    pub(crate) naps: Cell<usize>,
    /// The calls to targets until the user cancels the sync.
    pub(crate) cancel_after: Cell<Option<usize>>,
    /// The files that count as files of the older format.
    pub(crate) old_files: RefCell<HashSet<Checksum>>,
    /// Whether the program forgets to note its saves. That may cost comfort, but
    /// no data.
    pub(crate) is_forgetful: Cell<bool>,
    /// Whether its last call to a target was a look at the database. If it asks
    /// for the time then, it renames its file next.
    pub(crate) has_looked: Cell<bool>,
    /// Whether its medium has no room for a new working copy.
    pub(crate) is_full: Cell<bool>,
    /// Whether it may only read at its targets at present.
    pub(crate) is_read_only: Cell<bool>,
    /// Whether it reaches the servers with WebDAV through real connections.
    pub(crate) uses_http: Cell<bool>,
    files: Cell<u64>,
}

impl Device {
    /// A device whose working copy has this content.
    pub(crate) fn new(
        number: usize,
        stage: &Arc<Stage>,
        links: Vec<Link>,
        content: &Content,
        rng: Rng,
        offset: i64,
    ) -> Self {
        let format = Arc::clone(&stage.world().format);
        let files = 1 + (u64::try_from(number).unwrap() << 32);
        let disk = format.write(content, files);
        let checksum = Checksum::of(&disk);
        let shared = Arc::new(content.clone());
        stage.world().holdings.push(Holding {
            memory: Arc::clone(&shared),
            disk: shared,
            files: vec![disk.clone()],
        });
        stage.world().is_lied_to.push(false);
        stage.world().is_renaming.push(false);
        stage.world().sync_began.push(0);
        let state = State {
            memory: content.clone(),
            revision: 0,
            saved_revision: 0,
            last_seen: checksum,
            not_saved: Ledger::default(),
            disk,
            config: vec![Known::default(); links.len()],
            old_configs: Vec::new(),
            saves: Vec::new(),
            status: vec![Status::Pending; links.len()],
        };
        Self {
            number,
            stage: Arc::clone(stage),
            format,
            links,
            offset,
            rng: RefCell::new(rng),
            state: RefCell::new(state),
            now: Cell::new(START),
            ends_in: Cell::new(None),
            has_ended: Cell::new(false),
            edits: Cell::new(0),
            naps: Cell::new(0),
            cancel_after: Cell::new(None),
            old_files: RefCell::default(),
            is_forgetful: Cell::new(false),
            has_looked: Cell::new(false),
            is_full: Cell::new(false),
            is_read_only: Cell::new(false),
            uses_http: Cell::new(network::is_asked_for()),
            files: Cell::new(files),
        }
    }

    /// Does one step. `None` if the program has ended before it.
    pub(crate) fn step<R>(&self, act: impl FnOnce(&mut World) -> R) -> Option<R> {
        match self.ends_in.get() {
            Some(0) => self.has_ended.set(true),
            Some(steps) => self.ends_in.set(Some(steps - 1)),
            None => {}
        }
        if self.has_ended.get() {
            return None;
        }
        let result = self.stage.step(self.number, |world| {
            let result = act(world);
            (result, world.now)
        });
        let Some((result, now)) = result else {
            self.has_ended.set(true);
            return None;
        };
        self.now.set(now);
        Some(result)
    }

    /// The time for a change, by the clock of this device.
    pub(crate) fn time(&self) -> Time {
        Time::from_unix((self.now.get() + self.offset).div_euclid(1000)).unwrap()
    }

    fn new_file(&self, content: &Content) -> Vec<u8> {
        self.files.set(self.files.get() + 1);
        self.format.write(content, self.files.get())
    }

    /// One more call to a target is over.
    pub(crate) fn note_call(&self) {
        let calls = self.cancel_after.get();
        self.cancel_after
            .set(calls.map(|calls| calls.saturating_sub(1)));
    }

    /// The device falls asleep in the middle of its work.
    pub(crate) fn maybe_sleep(&self) {
        let time = {
            let mut rng = self.rng.borrow_mut();
            let falls_asleep = rng.permille(self.naps.get());
            falls_asleep.then(|| rng.milliseconds(1_200_000))
        };
        if let Some(time) = time {
            let _ = self.step(|world| {
                world.note(|| format!("device {} sleeps", self.number));
                world.wait_long(time);
            });
        }
    }

    /// Whether the working copy is not the one that the program knows.
    fn is_disk_foreign(&self) -> bool {
        let state = self.state.borrow();
        Checksum::of(&state.disk) != state.last_seen
    }

    /// Brings the working copy and the memory together and notes the new file in
    /// the configuration. `None` if the medium is full or the program has ended.
    pub(crate) fn save(&self) -> Option<()> {
        if self.is_disk_foreign() {
            // Another program has written it (DB-09).
            let mut state = self.state.borrow_mut();
            let other = self.format.read(&state.disk).unwrap();
            state.last_seen = Checksum::of(&state.disk);
            self.merge_into(&mut state, &other);
            // Whatever comes out, the file has to be the one of this program.
            state.revision += 1;
        }
        if self.state.borrow().is_saved() {
            return Some(());
        }
        if self.is_full.get() {
            let _ = self.step(|world| {
                world.note(|| format!("device {} has no room for the file", self.number));
            });
            return None;
        }
        let content = Arc::new(self.state.borrow().memory.clone());
        let file = self.new_file(&content);
        let after = Checksum::of(&file);
        let before = self.step(|world| {
            let mut state = self.state.borrow_mut();
            let before = Checksum::of(&state.disk);
            state.disk.clone_from(&file);
            state.last_seen = after;
            state.saved_revision = state.revision;
            world.ledger.append(&mut state.not_saved);
            let holding = &mut world.holdings[self.number];
            holding.memory = Arc::clone(&content);
            holding.disk = content;
            holding.files.push(file);
            world.note(|| format!("device {} saves", self.number));
            before
        })?;
        if self.is_forgetful.get() {
            return Some(());
        }
        // Two files, and the program can end between them.
        self.step(|world| {
            let mut state = self.state.borrow_mut();
            note_saves(&mut state.config, &[(before, after)]);
            state.saves.push((before, after));
            world.note(|| format!("device {} saves its configuration", self.number));
        })
    }

    fn merge_into(&self, state: &mut State, other: &Content) -> Adopted {
        let (merged, settings) = state.memory.merge(other).unwrap();
        if !merged.local.is_empty() || settings.is_local_changed {
            state.memory = Content {
                database: merged.database,
                settings: settings.settings,
            };
            state.revision += 1;
        }
        Adopted {
            changes: merged.local,
            log: merged.log,
            is_target_behind: !merged.remote.is_empty() || settings.is_remote_changed,
            is_target_incomplete: !merged.is_remote_complete || settings.is_remote_changed,
            revision: Revision(state.revision),
        }
    }

    /// Notes for the others what the memory holds now.
    pub(crate) fn publish(&self) {
        let memory = Arc::new(self.state.borrow().memory.clone());
        let _ = self.step(|world| world.holdings[self.number].memory = memory);
    }

    /// Runs a sync with the open database and remembers what it has found out,
    /// unless the program ends before.
    pub(crate) fn sync(&self, agreed: Agreed) -> Option<Outcome> {
        let known = self.state.borrow().config.clone();
        let start = self.start_sync("syncs")?;
        let mut connections = self.connections();
        let jobs = connections.iter_mut().zip(known).zip(&self.links);
        let jobs = jobs.map(|((connection, known), link)| Job {
            target: connection as &mut dyn Target,
            known,
            agreed,
            overwrites_directly: link.overwrites_directly,
        });
        let outcome = sync(&mut &*self, jobs.collect(), LIMIT, self);
        let reports: Vec<_> = outcome.targets.iter().cloned().map(Some).collect();
        self.end_sync(start, &reports)?;
        Some(outcome)
    }

    /// Sends the working copy without opening it.
    pub(crate) fn send_while_locked(&self, agreed: Agreed) -> Option<Vec<Option<Report>>> {
        let config = self.state.borrow().config.clone();
        let file = self.state.borrow().disk.clone();
        let start = self.start_sync("syncs while it is locked")?;
        let mut connections = self.connections();
        let mut reports = Vec::new();
        for ((connection, known), link) in connections.iter_mut().zip(config).zip(&self.links) {
            let job = Job {
                target: connection,
                known,
                agreed,
                overwrites_directly: link.overwrites_directly,
            };
            let copy = LockedCopy {
                file: &file,
                is_old_format: false,
            };
            reports.push(send_while_locked(job, copy, LIMIT, self));
        }
        self.end_sync(start, &reports)?;
        Some(reports)
    }

    fn connections(&self) -> Vec<Connection<'_>> {
        let numbers = 0..self.links.len();
        numbers
            .map(|number| Connection::new(self, number))
            .collect()
    }

    fn start_sync(&self, what: &str) -> Option<u64> {
        self.state.borrow_mut().saves.clear();
        self.step(|world| {
            world.is_lied_to[self.number] = false;
            world.is_renaming[self.number] = false;
            world.sync_began[self.number] = world.step;
            world.note(|| format!("device {} {what}", self.number));
            world.step
        })
    }

    /// Saves the configuration. `None` stands for a target that was not asked.
    fn end_sync(&self, start: u64, reports: &[Option<Report>]) -> Option<()> {
        self.step(|world| {
            let mut state = self.state.borrow_mut();
            let old = state.config.clone();
            state.old_configs.push(old);
            let saves = std::mem::take(&mut state.saves);
            for (number, (link, report)) in self.links.iter().zip(reports).enumerate() {
                let server = link.server;
                let code = report.as_ref().map(|report| report.status.code());
                world.note(|| format!("device {} target {server}: {code:?}", self.number));
                let Some(report) = report else {
                    continue;
                };
                if !world.is_lied_to[self.number] {
                    let before = state.config[number].arrived;
                    world.judge_report(server, self.number, report, start, before);
                }
                state.config[number] = report.known.clone();
                state.status[number] = report.status.clone();
            }
            note_saves(&mut state.config, &saves);
        })
    }
}

fn note_saves(config: &mut [Known], saves: &[(Checksum, Checksum)]) {
    for (before, after) in saves {
        for known in &mut *config {
            known.note_save(*before, *after);
        }
    }
}

impl State {
    pub(crate) fn is_saved(&self) -> bool {
        self.revision == self.saved_revision
    }
}

fn latest_change(database: &Database) -> Option<Moment> {
    let groups = database.groups().filter_map(|group| group.times.as_ref());
    let entries = database.entries();
    let entries = entries.filter_map(|entry| entry.current.times.as_ref());
    let changes = groups
        .chain(entries)
        .flat_map(|times| [times.last_modified.get(), times.location_changed.get()]);
    let latest = changes.flatten().max()?;
    latest.to_unix().map(Moment::from_seconds)
}

impl Local for &Device {
    type Version = Arc<Content>;

    fn working_copy(&mut self) -> Result<WorkingCopy, WorkingCopyFailed> {
        self.maybe_edit();
        if self.has_ended.get() {
            return Err(WorkingCopyFailed);
        }
        Ok(WorkingCopy {
            checksum: Checksum::of(&self.state.borrow().disk),
            is_old_format: false,
            mark: SaveMark::of(&self.state.borrow().disk),
        })
    }

    fn open(
        &mut self,
        file: Vec<u8>,
        _: &dyn Control,
    ) -> keemesh_core::Result<Opened<Self::Version>> {
        self.maybe_edit();
        let version = self.format.read(&file)?;
        Ok(Opened {
            is_old_format: self.old_files.borrow().contains(&Checksum::of(&file)),
            latest_change: latest_change(&version.database),
            version,
        })
    }

    fn adopt(&mut self, version: Self::Version) -> keemesh_core::Result<Adopted> {
        if self.has_ended.get() {
            return Err(keemesh_core::Error::Cancelled);
        }
        let adopted = self.merge_into(&mut self.state.borrow_mut(), &version);
        self.publish();
        self.maybe_edit();
        Ok(adopted)
    }

    fn save(&mut self) -> Result<Saved, WorkingCopyFailed> {
        Device::save(self).ok_or(WorkingCopyFailed)?;
        let state = self.state.borrow();
        Ok(Saved {
            file: state.disk.clone(),
            is_old_format: false,
            revision: Revision(state.saved_revision),
        })
    }
}

impl keemesh_core::crypto::Control for Device {
    fn is_cancelled(&self) -> bool {
        self.has_ended.get() || self.cancel_after.get() == Some(0)
    }

    fn progress(&self, _: Progress) {}
}

impl Control for Device {
    fn now(&self) -> Moment {
        moment(self.now.get() + self.offset)
    }

    fn uptime(&self) -> Duration {
        self.maybe_sleep();
        let time = self.step(|world| {
            world.is_renaming[self.number] = self.has_looked.get();
            world.now - START
        });
        Duration::from_millis(time.unwrap_or_default().try_into().unwrap())
    }

    fn pause(&self, duration: Duration) {
        connection::pause(self, duration);
    }
}
