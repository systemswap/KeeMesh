//! How a sync gets at a session that belongs to another thread (SYNC-25).

use std::{
    fmt,
    sync::{Arc, mpsc},
    time::Duration,
};

use keemesh_core::crypto::Control;

use crate::{
    JobControl, Session,
    error::{Error, Result},
};

/// How often a waiting sync looks whether it was cancelled.
const LOOK: Duration = Duration::from_millis(50);

/// A short piece of work for the thread that owns the session.
///
/// The owner hands it to [`Session::receive`] as soon as it can. There are three
/// kinds: taking a copy of the present state, which shares the memory with it,
/// putting the result of a merge in its place, and noting that the file has it.
/// None of them reads or writes a file.
///
/// Whoever cannot hand it over drops it, for example because the session is gone.
/// The sync ends then.
pub struct Visit {
    pub(crate) act: Act,
    pub(crate) sync: Arc<JobControl>,
}

pub(crate) type Act = Box<dyn FnOnce(&mut Session) + Send>;

impl fmt::Debug for Visit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Visit").finish_non_exhaustive()
    }
}

/// The way from a sync to the thread that owns its session.
pub trait SessionOwner {
    /// Passes a visit on. This is called in the thread of the sync and must not
    /// wait for the visit to be over.
    fn receive(&self, visit: Visit);
}

/// The side of the sync.
pub(super) struct Visitor<'o> {
    pub(super) owner: &'o dyn SessionOwner,
    pub(super) control: Arc<JobControl>,
}

impl Visitor<'_> {
    /// Does something with the session and waits for the result.
    ///
    /// # Errors
    ///
    /// [`keemesh_core::Error::Cancelled`] if the session is not available any
    /// more. It is not certain then whether `act` has run.
    pub(super) fn visit<R: Send + 'static>(
        &self,
        act: impl FnOnce(&mut Session) -> R + Send + 'static,
    ) -> Result<R> {
        let (sender, receiver) = mpsc::channel();
        self.owner.receive(Visit {
            act: Box::new(move |session| {
                // Nobody waits any more after a cancellation.
                let _ = sender.send(act(session));
            }),
            sync: Arc::clone(&self.control),
        });
        while !self.control.is_cancelled() {
            match receiver.recv_timeout(LOOK) {
                Ok(result) => return Ok(result),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => self.control.cancel(),
            }
        }
        Err(Error::Core(keemesh_core::Error::Cancelled))
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, path::PathBuf, thread};

    use super::*;

    /// An owner that does what it is told with every visit.
    struct Owner<F>(F);

    impl<F: Fn(Visit)> SessionOwner for Owner<F> {
        fn receive(&self, visit: Visit) {
            (self.0)(visit);
        }
    }

    fn visitor(owner: &dyn SessionOwner) -> Visitor<'_> {
        Visitor {
            owner,
            control: Arc::default(),
        }
    }

    #[test]
    fn the_result_comes_back() {
        let session = RefCell::new(Session::new(PathBuf::from("example")));
        let owner = Owner(|visit: Visit| (visit.act)(&mut session.borrow_mut()));
        let path = visitor(&owner).visit(|session| session.path().to_owned());
        assert_eq!(path, Ok(PathBuf::from("example")));
    }

    #[test]
    fn a_visit_that_is_dropped_ends_the_sync() {
        let owner = Owner(drop);
        let visitor = visitor(&owner);
        let cancelled = Err(Error::Core(keemesh_core::Error::Cancelled));
        assert_eq!(visitor.visit(|_| 1), cancelled);
        assert!(visitor.control.is_cancelled());
    }

    /// The user interface may be busy or gone.
    #[test]
    fn nobody_waits_for_ever() {
        let kept = RefCell::new(Vec::new());
        let owner = Owner(|visit| kept.borrow_mut().push(visit));
        let visitor = visitor(&owner);
        let control = Arc::clone(&visitor.control);
        let cancel = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            control.cancel();
        });
        assert!(visitor.visit(|_| 1).is_err());
        cancel.join().unwrap();
        // Doing it later is harmless.
        let mut session = Session::new(PathBuf::new());
        (kept.borrow_mut().pop().unwrap().act)(&mut session);
    }
}
