//! A device with this program and one with the original are in sync with the
//! same target. After a few times nobody writes any more, and nothing is
//! missing anywhere (SYNC-22, SYNC-23).
//!
//! The dangerous cases are those in which no time says what counts. The original
//! then keeps its own value. If this program insisted on another one, the two
//! would write the file to and fro for ever. What this program takes may depend
//! on the values, so every case is tried with both values exchanged.

mod cases;
mod limits;

use keemesh_core::{
    edit::{add_icon, change_entry, set_recycle_bin},
    kdbx::Limits,
    merge::merge,
    model::Database,
    secret::SecretBytes,
    xml,
};

use self::cases::{CASES, set_item};
use super::{
    cases::{set_group_name, set_title},
    opened::drop_unknown,
    values::{missing, missing_at_target},
};
use crate::{
    example::{at, current, database, file, uuid},
    random::without_limits,
    support::{default_key, unlock},
    tool::{Original, each},
};

/// How often both devices are in sync with the target. The last time nobody may
/// change anything.
const ROUNDS: usize = 4;

/// An entry with an icon in its history, a recycle bin, limits and an item of an
/// extension. The original has written it, so that all values are there.
fn old(original: &Original) -> Database {
    let mut old = without_limits(database());
    let [first, _] = [1, 2].map(|number| {
        let image = SecretBytes::from(vec![number; 8]);
        add_icon(&mut old, image, "Icon", at(-500)).unwrap()
    });
    let mut version = current(&old, 11).clone();
    version.custom_icon = first.into();
    change_entry(&mut old, uuid(11), version, at(-400)).unwrap();
    set_title(&mut old, 11, "Newer", -300);
    set_item(&mut old, "old", None, 1);
    set_recycle_bin(&mut old, Some(uuid(4)), at(1)).unwrap();
    sync(original, &old, &old)
}

/// What the original makes of its own database and the target.
fn sync(original: &Original, own: &Database, target: &Database) -> Database {
    let made = original.merge(&file(own), &file(target), &default_key());
    let (file, _) = unlock(&made.unwrap().0.data, &default_key()).unwrap();
    xml::read(&file.payload, &Limits::DESKTOP).unwrap().0
}

/// One device after the other is in sync with the target.
struct Family<'o> {
    original: &'o Original,
    here: Database,
    there: Database,
    target: Database,
    /// What this program has had or has read at the target.
    had: Vec<Database>,
}

impl<'o> Family<'o> {
    /// The target is the database of one of the two devices.
    fn new(original: &'o Original, [here, there]: [Database; 2], is_original_first: bool) -> Self {
        let target = if is_original_first { &there } else { &here };
        Self {
            original,
            target: target.clone(),
            had: vec![here.clone()],
            here,
            there,
        }
    }

    fn sync_there(&mut self) {
        self.there = sync(self.original, &self.there, &self.target);
        self.target = self.there.clone();
    }

    /// Returns whether something had to be changed on this device and in the
    /// target.
    fn sync_here(&mut self) -> [bool; 2] {
        self.had.push(self.target.clone());
        let merged = merge(&self.here, &self.target).unwrap();
        self.here = merged.database;
        if !merged.remote.is_empty() {
            self.target = self.here.clone();
        }
        [!merged.local.is_empty(), !merged.remote.is_empty()]
    }
}

/// What is wrong with a case, or nothing.
fn problems(original: &Original, devices: [Database; 2], is_original_first: bool) -> Vec<String> {
    let mut family = Family::new(original, devices, is_original_first);
    let mut problems = Vec::new();
    let mut last = [false; 2];
    for round in 0..ROUNDS {
        if round > 0 || !is_original_first {
            family.sync_there();
        }
        last = family.sync_here();
        let had: Vec<&Database> = family.had.iter().collect();
        let (lost, in_same_second) = missing(&had, &family.here);
        problems.extend(lost.into_iter().map(|what| format!("lost: {what}")));
        if in_same_second > 0 {
            problems.push("lost: a version of the same second".into());
        }
    }
    if last != [false; 2] {
        problems.push(format!("no rest: here and target written {last:?}"));
    }
    // If nobody writes any more, the target must have everything that it can hold.
    let left = missing_at_target(&family.here, &family.target, drop_unknown).into_iter();
    problems.extend(left.map(|what| format!("not in the target: {what}")));
    problems.sort();
    problems.dedup();
    problems
}

#[test]
fn a_device_with_the_original_and_this_program_come_to_rest() {
    let Some(original) = Original::find() else {
        return;
    };
    let mut all = Vec::new();
    for case in CASES {
        for is_exchanged in [false, true] {
            for is_original_first in [false, true] {
                all.push((case, is_exchanged, is_original_first));
            }
        }
    }
    let old = old(&original);
    let results = each(&all, |(case, is_exchanged, is_original_first)| {
        let (mut here, mut there) = (old.clone(), old.clone());
        (case.change)(&mut here, &mut there, *is_exchanged);
        let problems = problems(&original, [here, there], *is_original_first);
        let name = case.name;
        let how = format!("exchanged {is_exchanged}, original first {is_original_first}");
        (!problems.is_empty()).then(|| format!("{name}, {how}:\n    {}", problems.join("\n    ")))
    });
    assert_nothing_wrong(&results);
}

/// Both devices rename a group in the same second, and only this one has tags for
/// it. The name from the target counts, and the tags stay. They come to the
/// original with the next change (SYNC-22).
#[test]
fn tags_stay_if_another_name_counts() {
    let Some(original) = Original::find() else {
        return;
    };
    let old = old(&original);
    let (mut here, mut there) = (old.clone(), old);
    set_group_name(&mut here, 2, "Here", 50);
    here.group_mut(uuid(2)).unwrap().tags = Some("one;two".into());
    set_group_name(&mut there, 2, "There", 50);
    let mut family = Family::new(&original, [here, there], true);
    let of = |database: &Database| {
        let group = database.group(uuid(2)).unwrap();
        let tags = group.tags.as_ref().map(|tags| tags.expose().to_owned());
        (group.name().to_owned(), tags)
    };
    let expected = ("There".to_owned(), Some("one;two".to_owned()));
    assert_eq!(family.sync_here(), [true, false]);
    assert_eq!(of(&family.here), expected);
    family.sync_there();
    assert_eq!(family.sync_here(), [false, false]);
    assert_eq!(of(&family.here), expected);

    set_title(&mut family.here, 10, "Later", 60);
    assert_eq!(family.sync_here(), [false, true]);
    family.sync_there();
    assert_eq!(of(&family.there), expected);
    assert_eq!(family.sync_here(), [false, false]);
}

fn assert_nothing_wrong(results: &[Option<String>]) {
    let wrong: Vec<&str> = results.iter().flatten().map(String::as_str).collect();
    let (count, all) = (wrong.len(), results.len());
    assert!(wrong.is_empty(), "{count} of {all}:\n{}", wrong.join("\n"));
}
