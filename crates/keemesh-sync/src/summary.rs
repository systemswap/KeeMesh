//! What a sync has changed in the database, for the user (SYNC-21).

use std::collections::{BTreeMap, BTreeSet};

use keemesh_core::{
    merge::{Change, Changes, Log, ObjectChange, ObjectKind},
    model::Uuid,
};

use crate::local::Adopted;

/// What all merges of a sync did together.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    /// What is different in the database compared with the state before.
    pub changes: Changes,
    /// What the merges had to decide. Which side is meant is seen from this
    /// device.
    pub log: Log,
}

impl Summary {
    /// Adds what the next merge did.
    ///
    /// Two targets can both have changed the same entry. The user has one entry
    /// that has changed then, and not two.
    pub fn add(&mut self, adopted: &Adopted) {
        self.follow(&adopted.changes, &adopted.log);
    }

    /// Adds what later merges did together.
    pub fn append(&mut self, later: &Self) {
        self.follow(&later.changes, &later.log);
    }

    fn follow(&mut self, later: &Changes, log: &Log) {
        let mut objects: BTreeMap<(ObjectKind, Uuid), BTreeSet<Change>> = BTreeMap::new();
        for object in &self.changes.objects {
            let changes = objects.entry((object.kind, object.uuid)).or_default();
            changes.insert(object.change);
        }
        for object in &later.objects {
            let changes = objects.entry((object.kind, object.uuid)).or_default();
            follow(changes, object.change);
        }
        let objects = objects.into_iter().flat_map(|((kind, uuid), changes)| {
            let object = move |change| ObjectChange { uuid, kind, change };
            changes.into_iter().map(object)
        });
        self.changes.objects = objects.collect();
        self.changes.others |= later.others;

        let Log {
            changed_on_both_sides,
            possibly_changed_on_both_sides,
            discarded_moves,
            conflicts,
        } = log;
        let log = &mut self.log;
        add_new(&mut log.changed_on_both_sides, changed_on_both_sides);
        add_new(
            &mut log.possibly_changed_on_both_sides,
            possibly_changed_on_both_sides,
        );
        add_new(&mut log.discarded_moves, discarded_moves);
        add_new(&mut log.conflicts, conflicts);
    }
}

/// What has happened to an object after one more change.
fn follow(before: &mut BTreeSet<Change>, change: Change) {
    match change {
        // It was gone and is back, perhaps with another content.
        Change::New if before.remove(&Change::Deleted) => {
            before.insert(Change::Changed);
        }
        Change::New => {
            before.insert(Change::New);
        }
        // The user has never seen it.
        Change::Deleted if before.contains(&Change::New) => before.clear(),
        Change::Deleted => *before = BTreeSet::from([Change::Deleted]),
        Change::Changed | Change::Moved if before.contains(&Change::New) => {}
        Change::Changed | Change::Moved => {
            before.insert(change);
        }
    }
}

fn add_new<T: Clone + PartialEq>(list: &mut Vec<T>, more: &[T]) {
    for item in more {
        if !list.contains(item) {
            list.push(item.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use keemesh_core::merge::{DiscardedMove, Side};

    use super::*;
    use crate::local::Revision;

    const ONE: Uuid = Uuid::from_bytes([1; 16]);

    fn adopted(changes: &[Change]) -> Adopted {
        let object = |change: &Change| ObjectChange {
            uuid: ONE,
            kind: ObjectKind::Entry,
            change: *change,
        };
        Adopted {
            changes: Changes {
                objects: changes.iter().map(object).collect(),
                others: false,
            },
            log: Log::default(),
            is_target_behind: false,
            is_target_incomplete: false,
            revision: Revision(0),
        }
    }

    #[test]
    fn an_object_counts_once() {
        use Change::{Changed, Deleted, Moved, New};
        for (first, second, expected) in [
            (&[][..], &[New][..], &[New][..]),
            (&[New], &[New], &[New]),
            (&[New], &[Changed, Moved], &[New]),
            (&[New], &[Deleted], &[]),
            (&[Changed], &[Changed], &[Changed]),
            (&[Changed], &[Moved], &[Changed, Moved]),
            (&[Changed, Moved], &[Deleted], &[Deleted]),
            (&[Deleted], &[New], &[Changed]),
        ] {
            let mut summary = Summary::default();
            summary.add(&adopted(first));
            summary.add(&adopted(second));
            let found: Vec<_> = summary.changes.objects.iter().map(|it| it.change).collect();
            assert_eq!(found, expected, "{first:?} {second:?}");
            // The same in two parts.
            let [mut first, mut later] = [first, second].map(|changes| {
                let mut summary = Summary::default();
                summary.add(&adopted(changes));
                summary
            });
            later.changes.others = true;
            first.append(&later);
            assert_eq!(first.changes.objects, summary.changes.objects);
            assert!(first.changes.others);
        }
    }

    #[test]
    fn notes_of_all_merges_are_kept_once() {
        let mut one = adopted(&[]);
        one.log.discarded_moves = vec![DiscardedMove {
            group: ONE,
            side: Side::Local,
        }];
        let mut summary = Summary::default();
        summary.add(&one);
        one.log.discarded_moves[0].side = Side::Remote;
        one.changes.others = true;
        summary.add(&one);
        summary.add(&one);
        assert_eq!(summary.log.discarded_moves.len(), 2);
        assert!(summary.changes.others);
    }
}
