//! Puts a file at a target and proves that it is there (SYNC-26 to SYNC-29b).

use std::time::Duration;

use super::{
    access::{Access, Halt, Step},
    names,
};
use crate::{
    decide::{AfterCall, Method, after_withdrawal, after_write, because_of, method_for},
    fingerprint::Checksum,
    status::{Problem, Status},
    target::{Condition, Existing, Look, Place, RENAMED_WITHIN, TargetError},
};

/// The version at the target that is in the file to be sent. Only this one may
/// be replaced.
#[derive(Debug, Clone)]
pub(super) struct Basis {
    /// The look before it was loaded.
    pub(super) look: Look,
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
    /// Returns the look at the new file that belongs to its proof.
    pub(super) fn send(self, access: &mut Access<'_>, basis: Option<&Basis>) -> Step<Look> {
        let capabilities = access.capabilities();
        let settled = match basis {
            // The condition has to be true for one version only.
            Some(basis) if capabilities.checks_versions => Some(settled(access, basis)?),
            _ => None,
        };
        let basis = settled.as_ref().or(basis);
        let look = basis.map(|basis| &basis.look);
        let otherwise = match method_for(look, capabilities, self.overwrites_directly) {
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
        self.read_back(access, otherwise)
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
        let age_when_seen = look.age().unwrap_or_default().min(longest);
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
    fn read_back(self, access: &mut Access<'_>, otherwise: Halt) -> Step<Look> {
        let found = access.look(Place::Database).and_then(|look| {
            let file = look.is_some().then(|| access.load()).transpose()?;
            Ok(look.zip(file))
        });
        match found {
            Ok(Some((look, file))) if Checksum::of(&file) == self.checksum => Ok(look),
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
/// attributes prove nothing, the same holds from the loading on for a file that
/// looks the same.
fn last_look(access: &mut Access<'_>, basis: Option<&Basis>) -> Step<()> {
    let checked = match basis {
        Some(basis) if !basis.look.is_proof() => Some(confirmed(access, basis)?),
        _ => None,
    };
    let basis = checked.as_ref().or(basis);
    access.look_again(basis.map(|basis| &basis.look)).map(drop)
}

/// Makes sure that the target has the version `basis` and no other one that was
/// written in the same moment. A condition would hold for both.
fn settled(access: &mut Access<'_>, basis: &Basis) -> Step<Basis> {
    if basis.look.time_to_settle() == Some(Duration::ZERO) {
        Ok(basis.clone())
    } else {
        confirmed(access, basis)
    }
}

/// Loads the version `basis` once more when nobody can write in the same moment
/// any more, and compares the content.
pub(super) fn confirmed(access: &mut Access<'_>, basis: &Basis) -> Step<Basis> {
    let look = access.wait_until_settled(&basis.look)?;
    if Checksum::of(&access.load()?) == basis.checksum {
        let checksum = basis.checksum;
        Ok(Basis { look, checksum })
    } else {
        Err(Halt::Restart)
    }
}
