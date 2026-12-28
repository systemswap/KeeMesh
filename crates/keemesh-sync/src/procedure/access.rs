//! The way of the procedure to a target.

use std::time::Duration;

use crate::{
    decide::{AfterCall, after_error},
    status::{Problem, Status},
    target::{
        Capabilities, Condition, Control, Existing, Folder, Listing, Look, Place, Result,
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

    /// The content of the database.
    pub(super) fn load(&mut self) -> Step<Vec<u8>> {
        let limit = self.limit;
        self.ask(|target, control| target.load(Place::Database, limit, control))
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

    /// Takes another look and compares it with an earlier one. `None` stands for
    /// no file.
    pub(super) fn look_again(&mut self, before: Option<&Look>) -> Step<Option<Look>> {
        let look = self.look(Place::Database)?;
        let is_same = match (before, &look) {
            (Some(before), Some(look)) => before.attributes.is_same(&look.attributes),
            (None, None) => true,
            _ => false,
        };
        is_same.then_some(look).ok_or(Halt::Restart)
    }

    /// Waits until nobody can write in the same moment as the last writer any
    /// more, for three seconds at most. A target that does not tell its time or
    /// tells a wrong one has had the time then as well.
    pub(super) fn wait_until_settled(&mut self, before: &Look) -> Step<Look> {
        let mut rest = SETTLED_AFTER;
        loop {
            let look = self.look_again(Some(before))?.ok_or(Halt::Restart)?;
            let missing = look.time_to_settle().unwrap_or(SETTLED_AFTER);
            if missing.is_zero() || rest.is_zero() {
                return Ok(look);
            }
            // Not less than a moment, or a clock that stands still would keep
            // the loop going.
            let pause = missing.max(SETTLED_AFTER / 30).min(rest);
            self.control.pause(pause);
            rest = rest.saturating_sub(pause);
        }
    }
}
