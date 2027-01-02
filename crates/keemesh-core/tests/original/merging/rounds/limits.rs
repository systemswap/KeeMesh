//! The limits for the histories of the two devices.

use keemesh_core::{
    edit::{estimated_size, note_settings_change, set_history_limits},
    model::Database,
};

use super::{super::cases::set_title, Family, assert_nothing_wrong, old, problems};
use crate::{
    example::{at, current, uuid},
    tool::{Original, each},
};

/// One device allows more versions than before and uses them. The original
/// keeps its small limit, but takes the time of the change. Its limit must not
/// cost the other device a version (KDBX-11).
#[derive(Debug, Clone, Copy)]
struct Raised {
    small: u64,
    large: Option<u64>,
    /// The limit is not a number of versions but the size of so many.
    is_size: bool,
    /// The device with the original changes the entry as well.
    is_changed_there: bool,
    is_original_first: bool,
}

impl Raised {
    fn all() -> Vec<Self> {
        let limits = [
            (2, None, false),
            (2, Some(50), false),
            (2, Some(20), false),
            (3, Some(10), false),
            (3, None, false),
            (1, None, false),
            (2, None, true),
            (2, Some(50), true),
        ];
        let mut all = Vec::new();
        for (small, large, is_size) in limits {
            for is_changed_there in [false, true] {
                for is_original_first in [false, true] {
                    all.push(Self {
                        small,
                        large,
                        is_size,
                        is_changed_there,
                        is_original_first,
                    });
                }
            }
        }
        all
    }

    fn set(self, database: &mut Database, limit: Option<u64>, now: i64) {
        let size = estimated_size(current(database, 10)) + 10;
        let [items, size] = match self.is_size {
            true => [None, limit.map(|limit| limit * size)],
            false => [limit, None],
        };
        set_history_limits(database, items, size, at(now));
    }

    /// What is wrong, or nothing.
    fn problems(self, original: &Original, old: &Database) -> Vec<String> {
        let mut old = old.clone();
        self.set(&mut old, Some(self.small), 2);
        let (mut here, mut there) = (old.clone(), old);
        self.set(&mut here, self.large, 50);
        for number in 0..6 {
            set_title(&mut here, 10, &format!("Title {number}"), 60 + number);
        }
        // An earlier and the current version.
        let mut expected = 2 + 6;
        if self.is_changed_there {
            set_title(&mut there, 10, "There 1", 70);
            set_title(&mut there, 10, "There 2", 90);
            expected += 2;
        }
        let devices = [here.clone(), there.clone()];
        let mut wrong = problems(original, devices, self.is_original_first);

        // The entry is changed again and again.
        let mut family = Family::new(original, [here, there], self.is_original_first);
        // The current version does not count for the limit.
        let most = self.large.filter(|_| !self.is_size);
        let most = most.map_or(usize::MAX, |most| usize::try_from(most).unwrap() + 1);
        for round in 0..3 {
            family.sync_there();
            family.sync_here();
            let count = family.here.entry(uuid(10)).unwrap().versions().count();
            let expected_now = expected.min(most);
            if count != expected_now {
                wrong.push(format!(
                    "round {round}: {count} versions, not {expected_now}"
                ));
            }
            set_title(&mut family.here, 10, &format!("Later {round}"), 100 + round);
            expected += 1;
        }
        wrong
    }
}

#[test]
fn more_versions_than_the_original_keeps() {
    let Some(original) = Original::find() else {
        return;
    };
    let old = old(&original);
    let all = Raised::all();
    let results = each(&all, |case| {
        let wrong = case.problems(&original, &old);
        (!wrong.is_empty()).then(|| format!("{case:?}:\n    {}", wrong.join("\n    ")))
    });
    assert_nothing_wrong(&results);
}

/// The device with the original changes another general setting later. Nobody
/// has chosen its small limit again, but it comes with the newer time.
#[test]
fn another_setting_of_the_original_costs_no_version() {
    let Some(original) = Original::find() else {
        return;
    };
    let mut old = old(&original);
    set_history_limits(&mut old, Some(3), None, at(2));
    let (mut here, there) = (old.clone(), old);
    set_history_limits(&mut here, Some(50), None, at(50));
    for number in 0..6 {
        set_title(&mut here, 10, &format!("Title {number}"), 60 + number);
    }
    let mut family = Family::new(&original, [here, there], false);
    family.sync_there();
    family.there.meta.maintenance_history_days = 7.into();
    note_settings_change(&mut family.there, at(100));
    family.sync_there();
    family.sync_here();
    let versions = family.here.entry(uuid(10)).unwrap().versions();
    assert_eq!(versions.count(), 8);
}

/// Each device has another version of the same second in its history. This program
/// keeps both of them. The original removes the oldest versions when it opens the file,
/// while both still take room, and then it drops one of the two. An older version would
/// fit into the history at the target after that, but it never gets there.
#[test]
fn two_versions_of_one_second_in_a_full_history() {
    let Some(original) = Original::find() else {
        return;
    };
    let old = old(&original);
    let all: Vec<_> = (1..=6)
        .flat_map(|limit| [(limit, false), (limit, true)])
        .collect();
    let results = each(&all, |(limit, is_original_first)| {
        let (mut here, mut there) = (old.clone(), old.clone());
        set_history_limits(&mut there, Some(*limit), None, at(2));
        set_title(&mut here, 10, "Only here", 55);
        for (database, title) in [(&mut here, "Here"), (&mut there, "There")] {
            set_title(database, 10, title, 60);
            set_title(database, 10, "Last", 70);
        }
        // This device has more versions than that from another time, and the other one
        // has none of the older ones any more.
        here.meta = there.meta.clone();
        let history = &mut there.entry_mut(uuid(10)).unwrap().history;
        let versions = &mut history.as_mut().unwrap().versions;
        versions.drain(..versions.len() - 1);
        let wrong = problems(&original, [here, there], *is_original_first);
        let how = format!("limit {limit}, original first {is_original_first}");
        (!wrong.is_empty()).then(|| format!("{how}:\n    {}", wrong.join("\n    ")))
    });
    assert_nothing_wrong(&results);
}
