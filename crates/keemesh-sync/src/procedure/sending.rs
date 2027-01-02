//! Puts a file at a target and proves that it is there (SYNC-26 to SYNC-29b).

use std::time::Duration;

use super::{
    access::{Access, Halt, Seen, Step},
    names,
};
use crate::{
    decide::{
        AfterCall, Method, after_withdrawal, after_write, because_of, may_use_conditions,
        method_for,
    },
    fingerprint::Checksum,
    status::{Problem, Status},
    target::{Condition, Existing, Place, RENAMED_WITHIN, TargetError},
};

/// The version at the target that is in the file to be sent. Only this one may
/// be replaced.
#[derive(Debug, Clone)]
pub(super) struct Basis {
    /// The look before it was loaded.
    pub(super) seen: Seen,
    /// Its content.
    pub(super) checksum: Checksum,
}

/// The file to be sent.
#[derive(Clone, Copy)]
pub(super) struct Sending<'a> {
    pub(super) file: &'a [u8],
    pub(super) checksum: Checksum,
    /// See [`super::Job::overwrites_directly`].
    pub(super) overwrites_directly: bool,
}

impl Sending<'_> {
    /// Replaces the version `basis`, or creates the file if it is `None`.
    /// Returns the look at the new file that belongs to its proof, and how the file
    /// got there.
    pub(super) fn send(
        self,
        access: &mut Access<'_>,
        basis: Option<&Basis>,
    ) -> Step<(Seen, Method)> {
        let capabilities = access.capabilities();
        let settled = match basis {
            // The condition has to be true for one version only.
            Some(basis) if may_use_conditions(capabilities, self.overwrites_directly) => {
                Some(settled(access, basis)?)
            }
            _ => None,
        };
        let basis = settled.as_ref().or(basis);
        let look = basis.map(|basis| &basis.seen.look);
        let method = method_for(look, capabilities, self.overwrites_directly);
        let otherwise = match method {
            Method::Conditional => {
                let version = look.and_then(|look| look.attributes.version.as_ref());
                let condition = version.map_or(Condition::IfMissing, Condition::IfVersion);
                self.write_directly(access, condition)?
            }
            Method::Overwriting => {
                last_look(access, basis)?;
                let condition = match basis {
                    Some(_) => Condition::OverwriteUnseen,
                    None => Condition::IfMissing,
                };
                self.write_directly(access, condition)?
            }
            Method::Renaming => self.write_beside_and_rename(access, basis)?,
        };
        Ok((self.read_back(access, otherwise)?, method))
    }

    /// Writes the file in its place. Returns what follows if it turns out that it
    /// is not there.
    fn write_directly(self, access: &mut Access<'_>, condition: Condition<'_>) -> Step<Halt> {
        let result = access.write(Place::Database, self.file, condition);
        follow(after_write(result), Halt::Failed(doubt(result)))
    }

    /// The way for targets that do not check versions: the old file stays
    /// complete until the new one is. Returns the same as
    /// [`Sending::write_directly`].
    fn write_beside_and_rename(self, access: &mut Access<'_>, basis: Option<&Basis>) -> Step<Halt> {
        let name = names::temporary(&access.name(), access.capabilities().needs_extension);
        let name = name.map_err(|error| Halt::Stop(because_of(&error)))?;
        let temporary = Place::Beside(&name);
        let existing = match basis {
            Some(_) => Existing::Replace,
            None => Existing::Keep,
        };
        let result = self.write_beside(access, temporary).and_then(|written| {
            last_look(access, basis)?;
            if written.age(access) > RENAMED_WITHIN {
                return Err(Halt::TooLate);
            }
            put_in_place(access, temporary, existing)
        });
        if result.is_err() {
            // If this fails as well, the file is removed with the leftovers.
            let _ = access.delete(temporary);
        }
        result
    }

    /// Writes the new file beside the old one.
    fn write_beside(self, access: &mut Access<'_>, temporary: Place<'_>) -> Step<Written> {
        let started = access.uptime();
        match access.write(temporary, self.file, Condition::IfMissing) {
            // The target may still be writing.
            Err(error @ TargetError::Unknown) => Err(Halt::Failed(Problem::Target(error))),
            result => access.ask(|_, _| result),
        }?;
        let not_verified = Halt::Failed(Problem::NotVerified);
        let seen = access.uptime();
        let look = access.look(temporary)?.ok_or(not_verified.clone())?;
        // Half a file must not take the place of a whole one. Not every target
        // tells the size.
        let size = look.attributes.size;
        if size.is_some_and(|size| u64::try_from(self.file.len()) != Ok(size)) {
            return Err(not_verified);
        }
        let longest = access.uptime().saturating_sub(started);
        let is_told = look.clock.is_some() && look.attributes.modified.is_some();
        let age_when_seen = if is_told {
            // A file from the future is new for everybody who sees it.
            look.age().unwrap_or_default().min(longest)
        } else {
            longest
        };
        Ok(Written {
            seen,
            age_when_seen,
        })
    }

    /// Proves that the target has the file (SYNC-27).
    ///
    /// The content is compared and not only the attributes: another device can
    /// have written a file of the same size in the same moment.
    ///
    /// If the file disappears in between, that is no reason to begin again like
    /// before the sending: what follows is up to `otherwise`. It can say that a
    /// request is still on its way and that nobody may try again.
    fn read_back(self, access: &mut Access<'_>, otherwise: Halt) -> Step<Seen> {
        let found = access.look_at_database().and_then(|seen| {
            let Some(mut seen) = seen else {
                return Ok(None);
            };
            let file = access.load(&mut seen)?;
            Ok(Some((seen, file)))
        });
        match found {
            Ok(Some((seen, file))) if Checksum::of(&file) == self.checksum => Ok(seen),
            Ok(_) | Err(Halt::Restart) => Err(otherwise),
            Err(halt) => Err(halt),
        }
    }
}

/// When a new file was written that waits for its place.
///
/// Its age counts from the time that the target has given it, because that is
/// what other devices see later. The device can fall asleep before it hears that
/// the file is there. The clock of this device goes on from the first look, since
/// the one of the target can be set. The time that this look takes counts twice:
/// a file may be sent once more without need, but never takes its place too late.
struct Written {
    /// The time by the clock of this device immediately before the first look.
    seen: Duration,
    /// How old the file was then by the clock of the target, but not older than
    /// the attempt to write it. The files of a server can have the time of
    /// another computer than its answers.
    ///
    /// If the target does not tell its time, it is the whole attempt: another
    /// device can reach the same file in a way on which it learns the time.
    age_when_seen: Duration,
}

impl Written {
    fn age(&self, access: &Access<'_>) -> Duration {
        let since = access.uptime().saturating_sub(self.seen);
        since.saturating_add(self.age_when_seen)
    }
}

/// Lets the new file take the place of the old one. Returns the same as
/// [`Sending::write_directly`].
fn put_in_place(access: &mut Access<'_>, temporary: Place<'_>, existing: Existing) -> Step<Halt> {
    let result = access.rename(temporary, Place::Database, existing);
    let problem = doubt(result);
    if result != Err(TargetError::Unknown) {
        return follow(after_write(result), Halt::Failed(problem));
    }
    // The request can still be on its way. Without its file it has no effect any
    // more (SYNC-29b).
    let withdrawal = access.delete(temporary);
    let otherwise = match withdrawal {
        // It could still happen after the next attempt and replace what another
        // device has written until then.
        Err(TargetError::Unknown) => Halt::Stop(Status::Failed(problem)),
        _ => Halt::Failed(problem),
    };
    match after_withdrawal(withdrawal) {
        AfterCall::Again => Err(otherwise),
        after => follow(after, otherwise),
    }
}

/// What is wrong if the file is not there after this result.
fn doubt(result: Result<(), TargetError>) -> Problem {
    match result {
        Err(error) => Problem::Target(error),
        Ok(()) => Problem::NotVerified,
    }
}

fn follow(after: AfterCall, otherwise: Halt) -> Step<Halt> {
    match after {
        AfterCall::ReadBack => Ok(otherwise),
        AfterCall::Again => Err(Halt::Restart),
        AfterCall::Stop(status) => Err(Halt::Stop(status)),
    }
}

/// The last look at the old file, or at its place, before something follows that
/// the target does not check. Only one call may follow: whatever another device
/// does in between is overwritten, and comes back with its next sync. If the
/// attributes prove nothing, also because a clock was set in the meantime, the
/// same holds from the loading on for a file that looks the same.
fn last_look(access: &mut Access<'_>, basis: Option<&Basis>) -> Step<()> {
    let Some(basis) = basis else {
        return access.look_for_nothing();
    };
    if basis.seen.look.is_proof() {
        let seen = access.look_again(&basis.seen)?;
        if basis.seen.proves_unchanged(&seen) {
            return Ok(());
        }
    }
    let confirmed = confirmed(access, basis)?;
    access.look_again(&confirmed.seen).map(drop)
}

/// Makes sure that the target has the version `basis` and no other one that was
/// written in the same moment. A condition would hold for both.
///
/// The moment can come a second time if the clock of the target was set back since
/// the file was loaded. Only another look shows that. Servers make their versions
/// from size and time, so the condition does not help.
fn settled(access: &mut Access<'_>, basis: &Basis) -> Step<Basis> {
    if basis.seen.fits && basis.seen.look.time_to_settle() == Some(Duration::ZERO) {
        let seen = access.look_again(&basis.seen)?;
        if basis.seen.is_clock_steady(&seen) {
            let checksum = basis.checksum;
            return Ok(Basis { seen, checksum });
        }
    }
    confirmed(access, basis)
}

/// Loads the version `basis` once more when nobody can write in the same moment
/// any more, and compares the content.
pub(super) fn confirmed(access: &mut Access<'_>, basis: &Basis) -> Step<Basis> {
    let mut seen = access.wait_until_settled(&basis.seen)?;
    if Checksum::of(&access.load(&mut seen)?) == basis.checksum {
        let checksum = basis.checksum;
        Ok(Basis { seen, checksum })
    } else {
        Err(Halt::Restart)
    }
}
