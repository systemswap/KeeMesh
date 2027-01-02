//! The way of the procedure to a target.

use std::time::Duration;

use crate::{
    decide::{AfterCall, after_error},
    status::{Problem, Status},
    target::{
        Capabilities, Condition, Control, Existing, Folder, Listing, Look, Moment, Place, Result,
        SETTLED_AFTER, Target, TargetError,
    },
};

/// Why the work at a target does not simply go on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Halt {
    /// Begin again with a look. Another version is there, and nothing was sent.
    Restart,
    /// The same after something was sent, and it has not arrived. If there is no
    /// attempt left, this is the problem.
    Failed(Problem),
    /// Begin again. The new file has waited too long for its place.
    TooLate,
    /// Leave the target alone.
    Stop(Status),
}

pub(super) type Step<T> = core::result::Result<T, Halt>;

/// A look at the database, and when it was taken.
#[derive(Debug, Clone)]
pub(super) struct Seen {
    pub(super) look: Look,
    /// The time by the clock of this device, immediately after the answer: the
    /// target may have been silent for long before it.
    pub(super) at: Moment,
    /// Whether what was loaded afterwards is certainly this file. If it has another size,
    /// one of both comes from a cache, or only a part has arrived. If it is a content that
    /// was known before with other attributes, it has to come a second time.
    ///
    /// This look proves nothing about that content then. Otherwise an old content would
    /// be remembered with the new attributes: what another device has written would
    /// never be loaded, and it would be overwritten unseen.
    pub(super) fits: bool,
}

impl Seen {
    /// Whether nobody has written until a `later` look, as far as the attributes
    /// can prove that (SYNC-10).
    pub(super) fn proves_unchanged(&self, later: &Self) -> bool {
        self.fits && self.look.proves_unchanged(self.at, &later.look, later.at)
    }

    /// Whether no clock was set until a `later` look.
    pub(super) fn is_clock_steady(&self, later: &Self) -> bool {
        self.look.is_clock_steady(self.at, &later.look, later.at)
    }
}

/// A target that is not asked any more once that would be wrong.
pub(super) struct Access<'a> {
    target: &'a mut dyn Target,
    control: &'a dyn Control,
    /// The largest file that is loaded (KDBX-07).
    limit: u64,
    /// The error after which every other call is useless or harmful. A second
    /// login after a refused one can lock the device out (NET-24).
    closed: Option<TargetError>,
}

impl<'a> Access<'a> {
    pub(super) fn new(target: &'a mut dyn Target, control: &'a dyn Control, limit: u64) -> Self {
        Self {
            target,
            control,
            limit,
            closed: None,
        }
    }

    pub(super) fn control(&self) -> &'a dyn Control {
        self.control
    }

    pub(super) fn uptime(&self) -> Duration {
        self.control.uptime()
    }

    pub(super) fn name(&self) -> String {
        self.target.name().to_owned()
    }

    pub(super) fn capabilities(&self) -> Capabilities {
        self.target.capabilities()
    }

    /// Asks the target, unless that makes no sense any more.
    pub(super) fn call<T>(
        &mut self,
        call: impl FnOnce(&mut dyn Target, &dyn Control) -> Result<T>,
    ) -> Result<T> {
        if let Some(error) = self.closed {
            return Err(error);
        }
        if self.control.is_cancelled() {
            return Err(TargetError::Cancelled);
        }
        let result = call(self.target, self.control);
        if let Err(
            error @ (TargetError::NotReachable
            | TargetError::Busy(_)
            | TargetError::SignInRefused
            | TargetError::Certificate
            | TargetError::Unprotected),
        ) = &result
        {
            self.closed = Some(*error);
        }
        result
    }

    /// Like [`Access::call`], for a call that changes nothing.
    pub(super) fn ask<T>(
        &mut self,
        call: impl FnOnce(&mut dyn Target, &dyn Control) -> Result<T>,
    ) -> Step<T> {
        self.call(call).map_err(|error| match after_error(error) {
            AfterCall::Stop(status) => Halt::Stop(status),
            AfterCall::Again | AfterCall::ReadBack => Halt::Restart,
        })
    }

    pub(super) fn look(&mut self, place: Place<'_>) -> Step<Option<Look>> {
        self.ask(|target, control| target.look(place, control))
    }

    pub(super) fn look_at_database(&mut self) -> Step<Option<Seen>> {
        let look = self.look(Place::Database)?;
        let at = self.control.now();
        Ok(look.map(|look| Seen {
            look,
            at,
            fits: true,
        }))
    }

    /// The content of the database after this look at it. Notes in the look whether
    /// both can belong together.
    pub(super) fn load(&mut self, seen: &mut Seen) -> Step<Vec<u8>> {
        let limit = self.limit;
        let file = self.ask(|target, control| target.load(Place::Database, limit, control))?;
        let size = seen.look.attributes.size;
        seen.fits = size.is_none_or(|size| u64::try_from(file.len()) == Ok(size));
        Ok(file)
    }

    pub(super) fn list(&mut self) -> Step<Listing> {
        self.ask(|target, control| target.list(Folder::OfDatabase, control))
    }

    pub(super) fn write(
        &mut self,
        place: Place<'_>,
        file: &[u8],
        condition: Condition<'_>,
    ) -> Result<()> {
        self.call(|target, control| target.write(place, file, condition, control))
    }

    pub(super) fn rename(
        &mut self,
        from: Place<'_>,
        to: Place<'_>,
        existing: Existing,
    ) -> Result<()> {
        self.call(|target, control| target.rename(from, to, existing, control))
    }

    pub(super) fn delete(&mut self, place: Place<'_>) -> Result<()> {
        self.call(|target, control| target.delete(place, control))
    }

    /// Takes another look at the database, which has to look like `before`.
    pub(super) fn look_again(&mut self, before: &Seen) -> Step<Seen> {
        let before = &before.look.attributes;
        let seen = self.look_at_database()?;
        let same = seen.filter(|seen| before.is_same(&seen.look.attributes));
        same.ok_or(Halt::Restart)
    }

    /// Makes sure that there is still no database.
    pub(super) fn look_for_nothing(&mut self) -> Step<()> {
        let seen = self.look_at_database()?;
        seen.is_none().then_some(()).ok_or(Halt::Restart)
    }

    /// Waits until nobody can write in the same moment as the last writer any
    /// more, for three seconds at most. A target that does not tell its time or
    /// tells a wrong one has had the time then as well.
    pub(super) fn wait_until_settled(&mut self, before: &Seen) -> Step<Seen> {
        let mut rest = SETTLED_AFTER;
        loop {
            let seen = self.look_again(before)?;
            let missing = seen.look.time_to_settle().unwrap_or(SETTLED_AFTER);
            if missing.is_zero() || rest.is_zero() {
                return Ok(seen);
            }
            // Not less than a moment, or a clock that stands still would keep
            // the loop going.
            let pause = missing.max(SETTLED_AFTER / 30).min(rest);
            self.control.pause(pause);
            rest = rest.saturating_sub(pause);
        }
    }
}
