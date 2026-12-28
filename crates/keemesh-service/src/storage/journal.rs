//! Which file the working copy has replaced (SYNC-07, SYNC-11).

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use keemesh_sync::fingerprint::Checksum;

/// How many replacements are remembered. If there are more between two looks at
/// the journal, the first ones are missing, and the changes have to wait until
/// the database is unlocked. See [`keemesh_sync::fingerprint::Known::note_save`].
const LONGEST: usize = 1000;

/// A file took the place of another one and has everything that was in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Replacement {
    /// The file that was on the medium immediately before.
    pub(crate) before: Checksum,
    /// The new file.
    pub(crate) after: Checksum,
}

/// The states of a working copy since it was opened.
///
/// The only code that replaces a working copy writes here, so that no save can
/// be forgotten. What is noted stays true whatever happens later: it can be
/// applied late and more than once.
///
/// A clone is the same journal. It can be read while a save is running.
#[derive(Debug, Clone)]
pub(crate) struct Journal(Arc<Mutex<States>>);

#[derive(Debug)]
struct States {
    present: Checksum,
    replacements: VecDeque<Replacement>,
}

impl Journal {
    /// The journal of a file with this content.
    pub(super) fn new(present: Checksum) -> Self {
        Self(Arc::new(Mutex::new(States {
            present,
            replacements: VecDeque::new(),
        })))
    }

    /// A journal that begins with everything that is in this one. From now on,
    /// each of them has notes of its own.
    pub(super) fn fork(&self) -> Self {
        let states = self.lock();
        Self(Arc::new(Mutex::new(States {
            present: states.present,
            replacements: states.replacements.clone(),
        })))
    }

    /// The content that was read or written last.
    pub(crate) fn present(&self) -> Checksum {
        self.lock().present
    }

    /// The present file was replaced by one with everything that was in it.
    pub(super) fn note_replaced(&self, after: Checksum) {
        let mut states = self.lock();
        let before = std::mem::replace(&mut states.present, after);
        if states.replacements.len() >= LONGEST {
            states.replacements.pop_front();
        }
        states.replacements.push_back(Replacement { before, after });
    }

    /// There is another file now. Nothing is known about what it has of the one
    /// before.
    pub(super) fn note_other(&self, present: Checksum) {
        self.lock().present = present;
    }

    /// The replacements in their order.
    pub(crate) fn replacements(&self) -> Vec<Replacement> {
        self.lock().replacements.iter().copied().collect()
    }

    fn lock(&self) -> MutexGuard<'_, States> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_replacement_is_noted() {
        let [one, two, other, three] = [b"1", b"2", b"0", b"3"].map(|it| Checksum::of(it));
        let journal = Journal::new(one);
        let same = journal.clone();
        journal.note_replaced(two);
        journal.note_other(other);
        assert_eq!(same.present(), other);
        journal.note_replaced(three);
        let expected = [(one, two), (other, three)];
        let expected = expected.map(|(before, after)| Replacement { before, after });
        assert_eq!(same.replacements(), expected);
        assert_eq!(same.present(), three);
    }

    #[test]
    fn a_journal_does_not_grow_for_ever() {
        let journal = Journal::new(Checksum::of(b""));
        let states = 0..2 * LONGEST as u64;
        let states: Vec<_> = states.map(|it| Checksum::of(&it.to_le_bytes())).collect();
        for state in &states {
            journal.note_replaced(*state);
        }
        let noted = journal.replacements();
        assert_eq!(noted.len(), LONGEST);
        assert!(noted.windows(2).all(|pair| pair[0].after == pair[1].before));
        assert_eq!(noted.last().unwrap().after, *states.last().unwrap());
    }
}
