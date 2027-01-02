//! Which file the working copy has replaced (SYNC-07, SYNC-11), and whether it may
//! be replaced at all (KDBX-02).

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

#[derive(Debug, Clone)]
struct States {
    present: Checksum,
    /// Whether the present file is of version 3. Only other programs write such
    /// a file.
    is_old_format: bool,
    /// Whether the user has agreed that a file of version 4 takes the place of one
    /// of version 3.
    may_convert: bool,
    replacements: VecDeque<Replacement>,
}

impl Journal {
    /// The journal of a file with this content.
    pub(super) fn new(present: Checksum) -> Self {
        Self(Arc::new(Mutex::new(States {
            present,
            is_old_format: false,
            may_convert: false,
            replacements: VecDeque::new(),
        })))
    }

    /// A journal that begins with everything that is in this one. From now on,
    /// each of them has notes of its own.
    pub(super) fn fork(&self) -> Self {
        let states = self.lock().clone();
        Self(Arc::new(Mutex::new(states)))
    }

    /// The content that was read or written last.
    pub(crate) fn present(&self) -> Checksum {
        self.lock().present
    }

    /// The present file turned out to be of version 3.
    pub(crate) fn note_old_format(&self) {
        self.lock().is_old_format = true;
    }

    /// The user agrees that the file becomes one of version 4. This counts at once,
    /// also for a save that is running.
    pub(crate) fn allow_conversion(&self) {
        self.lock().may_convert = true;
    }

    /// Whether [`Journal::allow_conversion`] was called.
    pub(crate) fn may_convert(&self) -> bool {
        self.lock().may_convert
    }

    /// Whether the present file is of version 3 and has to stay one, because the
    /// user has not agreed to anything else (KDBX-02).
    pub(crate) fn needs_consent(&self) -> bool {
        let states = self.lock();
        states.is_old_format && !states.may_convert
    }

    /// The present file was replaced by one with everything that was in it.
    pub(super) fn note_replaced(&self, after: Checksum) {
        let mut states = self.lock();
        let before = std::mem::replace(&mut states.present, after);
        // This program writes nothing but version 4.
        states.is_old_format = false;
        if states.replacements.len() >= LONGEST {
            states.replacements.pop_front();
        }
        states.replacements.push_back(Replacement { before, after });
    }

    /// There is another file now. Nothing is known about what it has of the one
    /// before.
    pub(super) fn note_other(&self, present: Checksum, is_old_format: bool) {
        let mut states = self.lock();
        states.present = present;
        states.is_old_format = is_old_format;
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
        journal.note_other(other, false);
        assert_eq!(same.present(), other);
        journal.note_replaced(three);
        let expected = [(one, two), (other, three)];
        let expected = expected.map(|(before, after)| Replacement { before, after });
        assert_eq!(same.replacements(), expected);
        assert_eq!(same.present(), three);
    }

    /// What was agreed stays, and what a file is ends with it.
    #[test]
    fn only_a_file_of_version_3_needs_consent() {
        let [one, two] = [b"1", b"2"].map(|it| Checksum::of(it));
        let journal = Journal::new(one);
        assert!(!journal.needs_consent());
        journal.note_old_format();
        assert!(journal.needs_consent());
        assert!(journal.fork().needs_consent());
        journal.note_other(two, false);
        assert!(!journal.needs_consent());
        journal.note_other(one, true);
        assert!(journal.needs_consent());
        journal.allow_conversion();
        assert!(!journal.needs_consent() && journal.fork().may_convert());
        journal.note_other(two, true);
        assert!(!journal.needs_consent());

        let journal = Journal::new(one);
        journal.note_old_format();
        journal.note_replaced(two);
        assert!(!journal.needs_consent());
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
