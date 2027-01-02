//! Families whose devices have different programs. All of them are in sync with
//! one target.
//!
//! The original is played by the rules: other tests show that it does what they
//! say. So this needs no other program, and thousands of families take seconds.

use keemesh_core::{
    edit::{add_entry, new_entry, set_history_limits},
    merge::merge,
    model::Database,
};

use super::{
    opened::{drop_newer_parts, sync_with_original},
    pairs::{add_other_parts, versions},
    seeds,
    values::{missing, missing_at_target},
};
use crate::{example::at, maker::Maker, random::without_limits};

/// How often every device is in sync with the target until nobody may write any
/// more. Mostly two or three times are enough.
const ROUNDS: usize = 50;

/// What a device has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Program {
    Ours,
    Original,
    /// A program that opens the file at the target and saves it as KDBX 4.0. It
    /// has no copy of its own.
    Older,
}

use Program::{Older, Original, Ours};

struct Family {
    programs: Vec<Program>,
    /// The database of each device.
    devices: Vec<Database>,
    /// What each device has had itself or has read at the target.
    had: Vec<Vec<Database>>,
    target: Database,
    /// How many devices with this program had to write the target in the last
    /// round.
    writes: usize,
    /// Chooses the order of the devices.
    maker: Maker,
}

impl Family {
    /// `has_other_parts` gives the devices limits for the histories and content
    /// that some programs do not know.
    fn new(seed: u64, programs: &[Program], has_other_parts: bool) -> Self {
        let mut maker = Maker::new(seed, false);
        let devices = versions::<4>(&mut maker).map(without_limits);
        let mut devices = devices[..programs.len()].to_vec();
        let target = maker.below(devices.len());
        if has_other_parts {
            for own in &mut devices {
                add_other_parts(&mut maker, own);
            }
        }
        Self {
            programs: programs.to_vec(),
            target: devices[target].clone(),
            had: devices.iter().map(|own| vec![own.clone()]).collect(),
            devices,
            writes: 0,
            maker,
        }
    }

    /// The order is another one every time. If a device never saw the target before
    /// the original has shortened it again, it would not find out that a version is
    /// missing there because of a larger one behind it, and it would write its own
    /// version again and again.
    fn sync_all(&mut self) {
        self.writes = 0;
        let mut open: Vec<usize> = (0..self.devices.len()).collect();
        while !open.is_empty() {
            let next = self.maker.below(open.len());
            self.sync(open.swap_remove(next));
        }
    }

    fn sync(&mut self, number: usize) {
        let own = &mut self.devices[number];
        match self.programs[number] {
            Ours => {
                let had = &mut self.had[number];
                if had.last() != Some(&self.target) {
                    had.push(self.target.clone());
                }
                let merged = merge(own, &self.target).unwrap();
                *own = merged.database;
                if !merged.remote.is_empty() {
                    self.target = own.clone();
                    self.writes += 1;
                }
            }
            Original => {
                // It writes into its own file and into the target.
                *own = sync_with_original(own, &self.target).0;
                self.target = own.clone();
            }
            Older => {
                drop_newer_parts(&mut self.target);
                *own = self.target.clone();
            }
        }
    }

    /// What is no longer on the devices with this program although they had it.
    fn lost(&self) -> Vec<String> {
        let mut lost = Vec::new();
        for (number, now) in self.ours() {
            let had: Vec<&Database> = self.had[number].iter().collect();
            let (missing, in_same_second) = missing(&had, now);
            let missing = missing.into_iter();
            lost.extend(missing.map(|what| format!("lost on {number}: {what}")));
            if in_same_second > 0 {
                lost.push(format!("lost on {number}: a version of a second"));
            }
        }
        lost
    }

    /// An older program takes the time from every icon and from every item of the
    /// custom data. Devices that have other ones with a time do not find out then
    /// which is the newest (SYNC-19, SYNC-20). So nobody uses that program any more.
    fn come_to_rest(&mut self) {
        while let Some(older) = self.programs.iter().position(|own| *own == Older) {
            self.programs.remove(older);
            self.devices.remove(older);
            self.had.remove(older);
        }
        let mut quiet = 0;
        for _ in 0..ROUNDS {
            self.sync_all();
            // What the original writes can be a reason for the others the next time.
            quiet = if self.writes == 0 { quiet + 1 } else { 0 };
            if quiet == 2 {
                return;
            }
        }
    }

    /// The other devices are not used any more.
    fn keep_ours(&mut self) {
        self.devices = self.ours().map(|(_, own)| own.clone()).collect();
        self.had = vec![Vec::new(); self.devices.len()];
        self.programs = vec![Ours; self.devices.len()];
    }

    /// Who still writes, and what the target lacks although it can hold it. What a
    /// file of KDBX 4.0 cannot hold is no reason to write the target.
    fn unrest(&self) -> Vec<String> {
        let mut wrong = Vec::new();
        if self.writes > 0 {
            wrong.push(format!("{} still write", self.writes));
        }
        for (number, own) in self.ours() {
            let left = missing_at_target(own, &self.target, drop_newer_parts).into_iter();
            wrong.extend(left.map(|what| format!("only on {number}: {what}")));
        }
        wrong
    }

    /// The devices with this program.
    fn ours(&self) -> impl Iterator<Item = (usize, &Database)> {
        let devices = self.programs.iter().zip(&self.devices).enumerate();
        let ours = devices.filter(|(_, (program, _))| **program == Ours);
        ours.map(|(number, (_, own))| (number, own))
    }
}

/// The programs of a family, and whether its devices have other limits and
/// content that some programs do not know.
const FAMILIES: [(&[Program], bool); 6] = [
    (&[Ours, Ours, Original], false),
    (&[Ours, Ours, Ours], true),
    (&[Ours, Ours, Original], true),
    (&[Ours, Ours, Older], true),
    (&[Original, Ours, Ours], true),
    (&[Ours, Older, Ours, Original], true),
];

/// Fails if something is wrong with one of the families.
fn assert_nothing_wrong(name: &str, check: impl Fn(u64, &[Program], bool) -> Vec<String>) {
    let mut wrong = Vec::new();
    let mut count = [0; FAMILIES.len()];
    for seed in seeds(0, 100).0 {
        for (kind, (programs, has_other_parts)) in FAMILIES.into_iter().enumerate() {
            let what = check(seed, programs, has_other_parts);
            if !what.is_empty() {
                count[kind] += 1;
                wrong.push(format!("seed {seed}, {programs:?}: {}", what.join(", ")));
            }
        }
    }
    let shown = wrong
        .iter()
        .take(40)
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    assert!(wrong.is_empty(), "{name}, wrong {count:?}:\n{shown}");
}

/// Everything that a device with this program had or has read is there in the end,
/// or something newer has replaced it, or somebody has deleted it.
#[test]
fn families_lose_nothing() {
    assert_nothing_wrong("something is lost", |seed, programs, has_other_parts| {
        let mut family = Family::new(seed, programs, has_other_parts);
        for _ in 0..5 {
            family.sync_all();
        }
        family.lost()
    });
}

/// After a few times nobody writes any more, and what a device still has is in the
/// target, if this can hold it (SYNC-22, SYNC-23).
#[test]
fn families_come_to_rest() {
    assert_nothing_wrong("no rest", |seed, programs, has_other_parts| {
        let mut family = Family::new(seed, programs, has_other_parts);
        if programs.contains(&Older) {
            family.sync_all();
            family.sync_all();
        }
        family.come_to_rest();
        family.unrest()
    });
}

/// What one program drops at every save is only on the devices that have it until
/// one of them writes again. After that all devices with this program have the
/// same: nothing stays behind for ever (SYNC-22).
#[test]
fn devices_with_this_program_catch_up() {
    assert_nothing_wrong("left behind", |seed, programs, has_other_parts| {
        let mut family = Family::new(seed, programs, has_other_parts);
        for _ in 0..5 {
            family.sync_all();
        }
        family.keep_ours();
        for number in 0..family.devices.len() {
            let own = &mut family.devices[number];
            let top = own.root.uuid;
            let new = new_entry(own).unwrap();
            add_entry(own, top, new, at(200_000)).unwrap();
            family.sync(number);
        }
        family.sync_all();
        let mut left = Vec::new();
        for (from, own) in family.devices.iter().enumerate() {
            for (to, other) in family.devices.iter().enumerate() {
                let (missing, in_same_second) = missing(&[own], other);
                let missing = missing.into_iter();
                left.extend(missing.map(|what| format!("{from} has, {to} not: {what}")));
                if in_same_second > 0 {
                    left.push(format!("{from} has, {to} not: a version of a second"));
                }
            }
        }
        left
    });
}

/// Every device gets a smaller limit, one after the other, and the others are in
/// sync in between. A larger one can come back, but nobody goes on writing for
/// ever, and no version is missing for which a device always had room (KDBX-11).
#[test]
fn limits_are_lowered_one_after_the_other() {
    assert_nothing_wrong("lowered", |seed, programs, has_other_parts| {
        let mut family = Family::new(seed, programs, has_other_parts);
        let mut maker = Maker::new(seed + 1, false);
        for number in 0..programs.len() {
            if programs[number] == Older {
                continue;
            }
            let own = &mut family.devices[number];
            let limit = u64::try_from(1 + maker.below(4)).unwrap();
            let time = 150_000 + i64::try_from(number).unwrap() * 10;
            set_history_limits(own, Some(limit), None, at(time));
            family.had[number].push(own.clone());
            for _ in 0..maker.below(4) {
                family.sync(maker.below(programs.len()));
            }
        }
        family.come_to_rest();
        let mut wrong = family.unrest();
        wrong.extend(family.lost());
        wrong
    });
}
