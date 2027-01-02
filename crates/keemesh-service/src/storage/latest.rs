//! The order of saves that run at the same time.

use std::sync::{
    Mutex, MutexGuard, PoisonError, TryLockError,
    atomic::{AtomicBool, Ordering},
};

/// Something that is written again and again from different threads.
///
/// Every state has a number that grows. Only one state is written at a time,
/// and a state that is older than the written one is left out: the written
/// one contains its changes already.
#[derive(Debug)]
pub(crate) struct Latest<T> {
    state: Mutex<State<T>>,
    is_given_up: AtomicBool,
}

#[derive(Debug)]
struct State<T> {
    target: T,
    written: u64,
}

impl<T> Latest<T> {
    /// A target that has the state with the number 0.
    pub(crate) fn new(target: T) -> Self {
        Self {
            state: Mutex::new(State { target, written: 0 }),
            is_given_up: AtomicBool::new(false),
        }
    }

    /// A target that has the state with this number.
    pub(crate) fn with(target: T, number: u64) -> Self {
        let latest = Self::new(target);
        latest.lock().written = number;
        latest
    }

    /// Says that nobody wants the states any more that are not written yet.
    /// This never waits. Whoever writes asks before every step whether it
    /// still makes sense.
    pub(crate) fn give_up(&self) {
        self.is_given_up.store(true, Ordering::SeqCst);
    }

    /// Whether [`Latest::give_up`] was called.
    pub(crate) fn is_given_up(&self) -> bool {
        self.is_given_up.load(Ordering::SeqCst)
    }

    /// Whether this state or a newer one is written.
    pub(crate) fn has(&self, number: u64) -> bool {
        self.lock().written >= number
    }

    /// Writes a state, or returns `None` if it is not needed any more. Waits
    /// for a write that is going on. After an error, the state counts as not
    /// written.
    pub(crate) fn write<R, E>(
        &self,
        number: u64,
        write: impl FnOnce(&mut T) -> Result<R, E>,
    ) -> Result<Option<R>, E> {
        let mut state = self.lock();
        if state.written >= number {
            return Ok(None);
        }
        let result = write(&mut state.target)?;
        state.written = number;
        Ok(Some(result))
    }

    /// Works on the target and the number of the state that it has. Waits for a
    /// write that is going on.
    ///
    /// Whoever raises the number says that no older state is needed any more.
    pub(crate) fn settle<R>(&self, act: impl FnOnce(&mut T, &mut u64) -> R) -> R {
        let state = &mut *self.lock();
        act(&mut state.target, &mut state.written)
    }

    /// Like [`Latest::settle`] for somebody who must not wait: `None`, and nothing
    /// has happened, if a write is going on.
    pub(crate) fn settle_now<R>(&self, act: impl FnOnce(&mut T, &mut u64) -> R) -> Option<R> {
        let mut state = match self.state.try_lock() {
            Ok(state) => state,
            Err(TryLockError::Poisoned(error)) => error.into_inner(),
            Err(TryLockError::WouldBlock) => return None,
        };
        let state = &mut *state;
        Some(act(&mut state.target, &mut state.written))
    }

    /// Looks at the target. Waits for a write that is going on.
    pub(crate) fn look<R>(&self, look: impl FnOnce(&T) -> R) -> R {
        look(&self.lock().target)
    }

    /// A thread that has ended in the middle of a write leaves the target as
    /// after an error, so the next one can go on.
    fn lock(&self) -> MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(latest: &Latest<Vec<u64>>, number: u64) -> Option<()> {
        let push = |list: &mut Vec<u64>| -> Result<(), ()> {
            list.push(number);
            Ok(())
        };
        latest.write(number, push).unwrap()
    }

    #[test]
    fn an_older_state_never_follows_a_newer_one() {
        let latest = Latest::new(Vec::new());
        assert!(latest.has(0) && !latest.has(1));
        assert_eq!(write(&latest, 2), Some(()));
        assert_eq!(write(&latest, 1), None);
        assert_eq!(write(&latest, 2), None);
        assert_eq!(write(&latest, 3), Some(()));
        assert_eq!(latest.look(Clone::clone), [2, 3]);
        assert!(latest.has(1) && latest.has(3) && !latest.has(4));
    }

    #[test]
    fn a_failed_write_does_not_count() {
        let latest = Latest::new(Vec::new());
        assert_eq!(latest.write(1, |_| Err::<(), _>("full")), Err("full"));
        assert!(!latest.has(1));
        assert_eq!(write(&latest, 1), Some(()));
    }

    #[test]
    fn a_number_that_was_raised_keeps_older_states_away() {
        let latest = Latest::new(Vec::new());
        latest.settle(|list, written| {
            list.push(100);
            *written = 5;
        });
        assert_eq!(write(&latest, 5), None);
        assert_eq!(write(&latest, 6), Some(()));
        assert_eq!(latest.look(Clone::clone), [100, 6]);
    }

    #[test]
    fn who_must_not_wait_is_told_of_a_write() {
        let latest = Latest::new(Vec::new());
        let raise = |latest: &Latest<Vec<u64>>| latest.settle_now(|_, written| *written = 5);
        latest.settle(|_, _| assert_eq!(raise(&latest), None));
        assert!(!latest.has(1));
        assert_eq!(raise(&latest), Some(()));
        assert!(latest.has(5));
    }

    #[test]
    fn a_thread_that_ends_in_a_write_blocks_nobody() {
        let latest = Latest::new(Vec::new());
        std::thread::scope(|scope| {
            let end = || latest.write(1, |_| -> Result<(), ()> { panic!("on purpose") });
            assert!(scope.spawn(end).join().is_err());
        });
        assert_eq!(write(&latest, 1), Some(()));
    }

    #[test]
    fn threads_write_in_order() {
        let latest = Latest::new(Vec::new());
        std::thread::scope(|scope| {
            for number in 1..=50 {
                let latest = &latest;
                scope.spawn(move || write(latest, number));
            }
        });
        let written = latest.look(Clone::clone);
        assert!(written.is_sorted(), "{written:?}");
        assert_eq!(written.last(), Some(&50));
    }
}
