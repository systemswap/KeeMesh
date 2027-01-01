//! Several devices and a server, with somebody in between on every way.

use std::{
    collections::BTreeSet,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use keemesh_sync::{
    status::{Problem, Status},
    target::{Target, TargetError},
};

use super::{
    breaks::{Make, Site},
    control::User,
    device::{Device, empty, whole_titles_in},
    plays::Ended,
    wire::{Break, Place, Wire},
};

pub(super) const REFUSED: Status = Status::Failed(Problem::Target(TargetError::SignInRefused));

/// Sees the database at the server whenever something goes through a wire.
pub(super) struct Witness {
    pub(super) site: Box<dyn Site>,
    seen: Mutex<Option<Vec<u8>>>,
    problem: Mutex<Option<String>>,
}

impl Witness {
    fn look(&self) {
        let mut seen = self.seen.lock().unwrap();
        let now = self.site.database();
        if *seen == now {
            return;
        }
        let is_whole = now.as_ref().is_some_and(|it| whole_titles_in(it).is_some());
        if !is_whole && !(now.is_some() && self.site.can_be_half()) {
            let size = now.as_ref().map(Vec::len);
            let mut problem = self.problem.lock().unwrap();
            problem.get_or_insert(format!("no whole database at the server: {size:?}"));
        }
        *seen = now;
    }
}

/// A device with its own way to the server.
pub(super) struct Party {
    // The wire ends first, since the server waits for the end of its connections.
    pub(super) wire: Wire,
    device: Device,
    target: Option<Box<dyn Target + Send>>,
    /// How often the server has refused the login of this target.
    refusals: usize,
    /// Whether the target knows that.
    is_told: bool,
    /// Whether something of it is still on its way that it could not take back: the
    /// server has refused the next login, and nothing more is sent after that
    /// (NET-24).
    has_left_something: bool,
    /// What the user has entered here.
    entered: Vec<String>,
}

impl Party {
    /// After a refused login there is no second one (NET-24), except if the answer
    /// was lost: nobody knows then that it was refused.
    fn note_refusals(&mut self, count: usize, status: &Status, has_lost: bool) -> Result<()> {
        let is_known = status == &REFUSED;
        if self.is_told && (count > 0 || !is_known) {
            return Err(format!("{count} logins after a refusal: {status:?}"));
        }
        if count > 1 && !has_lost {
            return Err(format!("{count} refused logins, one after the other"));
        }
        self.refusals += count;
        if is_known && self.refusals == 0 {
            return Err("nobody has refused the login".to_owned());
        }
        // A refusal at the end, after the proof, changes nothing for this sync.
        self.is_told |= is_known || (count > 0 && !has_lost);
        Ok(())
    }
}

pub(super) struct Play {
    pub(super) parties: Vec<Party>,
    pub(super) witness: Arc<Witness>,
    pub(super) user: User,
    /// Everything that was at the server at some time.
    was_there: BTreeSet<String>,
    /// Whether two devices have written at the same moment, so that the server can
    /// have lost something without a check of its own.
    was_crowded: bool,
    pub(super) trace: Vec<String>,
}

pub(super) type Result<T> = core::result::Result<T, String>;

impl Play {
    pub(super) fn new(make: Make, count: usize) -> Self {
        let user = User::new();
        let witness = Arc::new(Witness {
            site: make(&user),
            seen: Mutex::default(),
            problem: Mutex::default(),
        });
        let first = Device::new(empty());
        let party = |device: Device| {
            let seen = Arc::clone(&witness);
            Party {
                wire: Wire::new(witness.site.server(), move || seen.look()),
                device,
                target: None,
                refusals: 0,
                is_told: false,
                has_left_something: false,
                entered: Vec::new(),
            }
        };
        let others: Vec<Device> = (1..count).map(|_| first.other()).collect();
        Self {
            parties: std::iter::once(first).chain(others).map(party).collect(),
            witness,
            user,
            was_there: BTreeSet::new(),
            was_crowded: false,
            trace: Vec::new(),
        }
    }

    pub(super) fn enter(&mut self, number: usize) {
        let party = &mut self.parties[number];
        let title = format!("{number}-{}", party.entered.len());
        party.device.enter(&title);
        party.entered.push(title);
        self.trace.push(format!("device {number} enters something"));
    }

    /// One sync, with something that happens at a place, and another device that
    /// can sync then.
    pub(super) fn sync(
        &mut self,
        number: usize,
        plan: Option<(Place, Break)>,
        other: usize,
    ) -> Result<Status> {
        let user = &self.user;
        let site = &*self.witness.site;
        let [one, other] = self.parties.get_disjoint_mut([number, other]).unwrap();
        one.wire.begin(plan);
        let address = one.wire.address();
        let target = one.target.get_or_insert_with(|| site.target(address));
        let (device, wire) = (&mut one.device, &one.wire);
        let is_done = AtomicBool::new(false);
        let mut in_between = None;
        let refused = site.refused_logins().len();
        let (status, has_written) = thread::scope(|scope| {
            let call = scope.spawn(|| {
                let result = device.sync(&mut **target, user);
                is_done.store(true, Ordering::SeqCst);
                result
            });
            while !is_done.load(Ordering::SeqCst) && !call.is_finished() {
                let Some(event) = wire.wait_for_event() else {
                    if wire.is_silent() {
                        user.wait(Duration::from_secs(1));
                    }
                    continue;
                };
                match event {
                    Break::Meanwhile => {
                        other.wire.begin(None);
                        let address = other.wire.address();
                        let target = other.target.get_or_insert_with(|| site.target(address));
                        let (device, wire) = (&mut other.device, &other.wire);
                        // Its connection can be silent since the end of its last sync.
                        let sync = || device.sync(&mut **target, user);
                        in_between = Some(user.hurry(|| wire.is_silent(), sync));
                    }
                    Break::Restarts => {
                        site.forget_everybody();
                        other.wire.end_all();
                    }
                    Break::Expires => site.forget_everybody(),
                    Break::Locked => site.refuse_logins(true),
                    _ => {}
                }
                wire.go_on();
            }
            call.join().unwrap()
        });
        let what = plan.map_or_else(String::new, |plan| {
            let was_reached = !wire.is_planned();
            format!(", {plan:?} reached: {was_reached}, in between: {in_between:?}")
        });
        self.trace.push(format!(
            "device {number} syncs: {status:?}, has written: {has_written}{what}"
        ));
        let loss = plan.filter(|(_, event)| event.loses_something());
        let has_lost_something = loss.is_some() && !one.wire.is_planned();
        let is_late = has_lost_something && matches!(plan, Some((_, Break::Late)));
        one.has_left_something |= is_late && status == REFUSED;
        // Another device can be refused at the same time, or only now for something
        // that it has sent before its connection broke.
        let refusals = site.refused_logins().split_off(refused);
        let count = |wire: &Wire| refusals.iter().filter(|port| wire.has(**port)).count();
        if let Some((status, has_written)) = &in_between {
            self.was_crowded |= has_written;
            other.note_refusals(count(&other.wire), status, false)?;
        }
        one.note_refusals(count(&one.wire), &status, has_lost_something)?;
        self.judge()?;
        if status == Status::Synced && !self.was_crowded {
            let has_all = self.parties[number].device.titles();
            let has_all = has_all.iter().all(|title| self.was_there.contains(title));
            let is_right = has_all || in_between.is_some();
            return is_right
                .then_some(status)
                .ok_or_else(|| "synced, but something is not at the server".to_owned());
        }
        Ok(status)
    }

    /// Whether everything is as it always has to be.
    pub(super) fn judge(&mut self) -> Result<()> {
        self.judge_after(false)
    }

    /// `is_replaced`: a late request can have put an older version there.
    fn judge_after(&mut self, is_replaced: bool) -> Result<()> {
        self.witness.look();
        if let Some(problem) = self.witness.problem.lock().unwrap().take() {
            return Err(problem);
        }
        let site = &self.witness.site;
        let now = match site.database() {
            // If it is half, it has to come back with everything that was there before.
            Some(file) => whole_titles_in(&file).map(BTreeSet::from_iter),
            None => Some(BTreeSet::new()),
        };
        let may_lose = (self.was_crowded || is_replaced) && !site.checks_versions();
        if let Some(now) = now {
            if !may_lose && !self.was_there.is_subset(&now) {
                let lost: Vec<_> = self.was_there.difference(&now).collect();
                return Err(format!("the server has lost {lost:?}"));
            }
            self.was_there = now;
        }
        for party in &self.parties {
            let has = party.device.titles();
            if !party.entered.iter().all(|title| has.contains(title)) {
                return Err(format!(
                    "a device has lost something of {:?}",
                    party.entered
                ));
            }
        }
        Ok(())
    }

    /// The database is whole now, also at a server that can have half of one.
    pub(super) fn demand_whole(&self) -> Result<()> {
        let file = self.witness.site.database();
        let is_whole = file.is_none_or(|file| whole_titles_in(&file).is_some());
        let problem = || "the database is still half".to_owned();
        is_whole.then_some(()).ok_or_else(problem)
    }

    /// What was still on its way arrives now.
    ///
    /// Without a check at the server nobody can keep a late renaming from replacing
    /// what another device has written since then, if the device it comes from was
    /// not let in again to end it (SYNC-29b). The other device still has its entries
    /// and brings them back with its next sync, which [`Play::rest`] checks.
    pub(super) fn deliver(&mut self) -> Result<()> {
        self.parties.iter().for_each(|party| party.wire.deliver());
        self.trace.push("late requests arrive".to_owned());
        let mut is_replaced = false;
        for party in &mut self.parties {
            is_replaced |= std::mem::take(&mut party.has_left_something);
        }
        self.judge_after(is_replaced)
    }

    /// The program of a device starts again, or the user has entered the password
    /// once more.
    pub(super) fn renew_target(&mut self, number: usize) {
        let party = &mut self.parties[number];
        party.target = None;
        party.refusals = 0;
        party.is_told = false;
        self.trace.push(format!("device {number} begins anew"));
    }

    /// Everybody has the right password, and nothing goes wrong any more.
    pub(super) fn rest(&mut self) -> Result<()> {
        self.trace.push("everything works from now on".to_owned());
        self.deliver()?;
        self.witness.site.refuse_logins(false);
        for number in 0..self.parties.len() {
            if self.parties[number].refusals > 0 {
                self.renew_target(number);
            }
        }
        // A session that has ended in the meantime is only noticed after a rest.
        self.user.wait(Duration::from_secs(10));
        if self.demand_whole().is_err() {
            // The others cannot do anything about it, and do not. Only who has sent it
            // knows what it is.
            for number in 0..self.parties.len() {
                let status = self.sync(number, None, (number + 1) % self.parties.len())?;
                let may_be = matches!(status, Status::Failed(Problem::Unreadable(_)));
                if status != Status::Synced && !may_be {
                    return Err(format!("beside half a database: {status:?}"));
                }
            }
            self.demand_whole()?;
        }
        for _ in 0..2 {
            self.sync_all()?;
        }
        let mut all: Vec<String> = self
            .parties
            .iter()
            .flat_map(|it| it.entered.clone())
            .collect();
        all.sort_unstable();
        let file = self.witness.site.database().ok_or("no database")?;
        let at_server = whole_titles_in(&file);
        if at_server.as_ref() != Some(&all) {
            return Err(format!("at the server: {at_server:?}, entered: {all:?}"));
        }
        for party in &self.parties {
            let has = party.device.titles();
            if has != all {
                return Err(format!("a device has {has:?}, entered: {all:?}"));
            }
        }

        // A day later the server has noticed who is gone, and the next one who writes
        // removes what was left behind.
        self.parties.iter().for_each(|party| party.wire.finish());
        self.witness.site.forget_everybody();
        self.user.wait(Duration::from_secs(25 * 60 * 60));
        self.enter(0);
        self.sync_all()?;
        let names = self.witness.site.names();
        if names.len() != 1 {
            return Err(format!("still there: {names:?}"));
        }
        Ok(())
    }

    pub(super) fn sync_all(&mut self) -> Result<()> {
        for number in 0..self.parties.len() {
            let status = self.sync(number, None, (number + 1) % self.parties.len())?;
            if status != Status::Synced {
                return Err(format!("nothing goes wrong, but: {status:?}"));
            }
        }
        Ok(())
    }

    pub(super) fn end(&mut self, result: Result<()>) -> Ended {
        Ended {
            trace: std::mem::take(&mut self.trace),
            result,
        }
    }
}
