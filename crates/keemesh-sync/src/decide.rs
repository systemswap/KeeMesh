//! What to do next. Everything here only decides: it reads nothing, writes
//! nothing and asks nobody.
//!
//! The functions follow the way of one target through a sync:
//!
//! 1. Is there anything to do? [`after_look`]
//! 2. Is the content new? [`after_load`]
//! 3. May it be merged? [`after_open`]
//! 4. Does the target need the result, and may it be written? [`before_write`]
//! 5. How is it written? [`method_for`]
//! 6. What is known now? [`after_write`], [`after_withdrawal`]
//!
//! Without the master password there is no merge. [`before_look_while_locked`]
//! and [`after_load_while_locked`] decide in that case (SYNC-07).

use std::time::Duration;

use keemesh_core::{Error, error::ParameterProblem, merge::MergeProblem};

use crate::{
    fingerprint::{Checksum, Known},
    status::{Problem, Question, Status},
    target::{Capabilities, Look, Moment, TargetError},
};

/// How far the clocks may differ (SYNC-24).
pub const CLOCKS_MAY_DIFFER: Duration = Duration::from_secs(5 * 60);

/// How far a change may be in the future (SYNC-24).
pub const FUTURE_MAY_BE: Duration = Duration::from_secs(24 * 60 * 60);

/// What the user has agreed to for a target.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Agreed {
    /// Create the file again after it has disappeared (SYNC-32a).
    pub create_again: bool,
    /// Move a file that is damaged out of the way and write a new one
    /// (SYNC-29a).
    pub replace_unreadable: bool,
    /// Go on although the clocks differ or changes come from the future
    /// (SYNC-24).
    pub other_clock: bool,
    /// Replace a file of KDBX 3.1 by one of the newer format (KDBX-02a).
    pub conversion: bool,
}

/// What follows from the look at the target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AfterLook {
    /// Nothing. The target has everything, and nothing is new there.
    Nothing,
    /// Load the file.
    Load,
    /// Write the first file there.
    Create,
    /// Leave the target alone.
    Stop(Status),
}

/// Decides after the first look at a target, or if `look` is `None`, after it
/// was found that there is no file (SYNC-10, SYNC-32).
#[must_use]
pub fn after_look(
    look: Option<&Look>,
    known: &Known,
    working_copy: Checksum,
    capabilities: Capabilities,
    agreed: Agreed,
    now: Moment,
) -> AfterLook {
    let Some(look) = look else {
        return if known.fingerprint.is_some() && !agreed.create_again {
            AfterLook::Stop(Status::Missing)
        } else if !capabilities.is_writable {
            AfterLook::Stop(Status::ReadOnly)
        } else {
            AfterLook::Create
        };
    };
    let is_pending = known.is_pending(working_copy);
    if is_unchanged(look, known, now) && !is_pending {
        return AfterLook::Nothing;
    }
    // Only the proof is missing, for example because a clock was set. Most likely
    // nothing is new, and then the clocks do not matter: the content decides first
    // whether somebody has to be asked.
    let fingerprint = known.fingerprint.as_ref();
    let looks_same = fingerprint.is_some_and(|it| it.look.attributes.is_same(&look.attributes));
    match about_clocks(look, agreed, now) {
        Some(status) if is_pending || !looks_same => AfterLook::Stop(status),
        _ => AfterLook::Load,
    }
}

/// Whether the target certainly still has the file that is known (SYNC-10). `now` is
/// the time of the look by the clock of this device.
#[must_use]
pub fn is_unchanged(look: &Look, known: &Known, now: Moment) -> bool {
    let fingerprint = known.fingerprint.as_ref();
    fingerprint.is_some_and(|fingerprint| fingerprint.proves_unchanged(look, now))
}

/// The question that the user has to answer before a merge if the clocks differ
/// (SYNC-24), or `None` if there is none.
#[must_use]
pub fn about_clocks(look: &Look, agreed: Agreed, now: Moment) -> Option<Status> {
    let target = look.clock?;
    let is_open = target.distance(now) > CLOCKS_MAY_DIFFER && !agreed.other_clock;
    let device = now;
    is_open.then_some(Status::Confirm(Question::Clocks { device, target }))
}

/// What follows from the content of the file at the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterLoad {
    /// It is what is expected, and the target has everything. Only the
    /// attributes are new.
    UpToDate,
    /// It is the known file, or one that was sent from here, and the working copy
    /// certainly includes it: an older state of the same database and no other side.
    /// Replace it without a merge.
    Included,
    /// It is the version that has just been merged.
    Merged,
    /// Open it.
    Open,
}

/// Decides by the content of a file. `merged` is the version of this target that
/// is already in the open database.
///
/// An older state must not be merged. What both sides have changed in the same
/// second is decided in favour of the target (SYNC-17a, SYNC-20), so a second
/// change in one second would be taken back here. With two targets, the one that has
/// not changed would undo what has just come from the other one.
#[must_use]
pub fn after_load(
    loaded: Checksum,
    known: &Known,
    working_copy: Checksum,
    merged: Option<Checksum>,
) -> AfterLoad {
    let fingerprint = known.fingerprint.as_ref().map(|it| it.checksum);
    let is_known = fingerprint == Some(loaded);
    if loaded == working_copy || is_known && !known.is_pending(working_copy) {
        AfterLoad::UpToDate
    } else if is_known && known.includes == Some(working_copy)
        || known.has_sent(loaded, working_copy)
    {
        AfterLoad::Included
    } else if merged == Some(loaded) {
        AfterLoad::Merged
    } else {
        // Also if it is the known version and only the working copy is another one.
        // Somebody can have put back an older working copy from a backup, which
        // lacks something that the target has.
        AfterLoad::Open
    }
}

/// What follows from the attempt to open the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AfterOpen {
    /// Merge it.
    Merge,
    /// Move it out of the way, and write a new file.
    SetAside,
    /// Write the working copy over it. It is what has arrived of a file that was
    /// sent from here, and everything in it is in the working copy (SYNC-29a).
    Replace,
    /// Leave the target alone.
    Stop(Status),
}

/// Decides after a file was opened, with the time of the latest change in it, or
/// after that has failed. `is_rest` says whether it was sent from here and has
/// perhaps arrived only in part.
#[must_use]
pub fn after_open(
    opened: Result<Option<Moment>, &Error>,
    is_rest: bool,
    capabilities: Capabilities,
    agreed: Agreed,
    now: Moment,
) -> AfterOpen {
    let may_replace = agreed.replace_unreadable && capabilities.is_writable;
    match opened {
        Ok(Some(change))
            if !agreed.other_clock
                && change
                    .since(now)
                    .is_some_and(|future| future > FUTURE_MAY_BE) =>
        {
            let device = now;
            AfterOpen::Stop(Status::Confirm(Question::FromTheFuture { device, change }))
        }
        Ok(_) => AfterOpen::Merge,
        Err(error) if is_damage(error) && is_rest => AfterOpen::Replace,
        Err(error) if is_damage(error) && may_replace => AfterOpen::SetAside,
        Err(error) => AfterOpen::Stop(because_of(error)),
    }
}

/// Whether nobody can read the file, not even with another key or another
/// program.
fn is_damage(error: &Error) -> bool {
    match error {
        Error::NotKdbx | Error::Damaged(_) | Error::Document(_) => true,
        // Another program may know what this one cannot compute.
        Error::KdfParameter { problem, .. } => *problem != ParameterProblem::NotSupported,
        _ => false,
    }
}

/// How a target stands if its file cannot be opened or merged.
#[must_use]
pub fn because_of(error: &Error) -> Status {
    match error {
        Error::Cancelled => Status::Cancelled,
        Error::WrongKey | Error::KeyComponentMissing(_) | Error::KeyComponentPending(_) => {
            Status::Confirm(Question::MasterKey)
        }
        Error::ConfirmationNeeded(costs) => Status::Confirm(Question::Cost(costs.clone())),
        Error::Merge(MergeProblem::DifferentDatabases) => Status::Failed(Problem::OtherDatabase),
        error if is_damage(error) => Status::Failed(Problem::Unreadable(error.clone())),
        error => Status::Failed(Problem::Database(error.clone())),
    }
}

/// What follows from the merge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BeforeWrite {
    /// The target has everything.
    Nothing,
    /// Write it.
    Write,
    /// It would have to be written and must not be.
    Stop(Status),
}

/// Decides whether a target is written. `needs_file` says whether it lacks
/// something that the working copy has (SYNC-22), and `is_old_format` whether the
/// file there is of KDBX 3.1.
#[must_use]
pub fn before_write(
    needs_file: bool,
    is_old_format: bool,
    is_working_copy_old_format: bool,
    capabilities: Capabilities,
    agreed: Agreed,
) -> BeforeWrite {
    let is_conversion = is_old_format && !is_working_copy_old_format;
    if !needs_file {
        BeforeWrite::Nothing
    } else if !capabilities.is_writable {
        BeforeWrite::Stop(Status::ReadOnly)
    } else if is_conversion && !agreed.conversion {
        BeforeWrite::Stop(Status::Confirm(Question::Conversion))
    } else {
        BeforeWrite::Write
    }
}

/// How a file gets to the target (SYNC-26, SYNC-26b).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// One request with a condition that the server checks.
    Conditional,
    /// A file with another name that takes the place of the old one.
    Renaming,
    /// Directly over the old file, without a check by the target.
    Overwriting,
}

/// Whether a file may be written in its place with a condition, as soon as there is
/// a version for it. If the target can do nothing else than overwrite the old file,
/// a condition is always better than none.
#[must_use]
pub fn may_use_conditions(capabilities: Capabilities, overwrites_directly: bool) -> bool {
    capabilities.checks_versions && (capabilities.writes_in_place || overwrites_directly)
}

/// Chooses the method. `look` is the file that is to be replaced, or `None` if
/// there is none.
#[must_use]
pub fn method_for(
    look: Option<&Look>,
    capabilities: Capabilities,
    overwrites_directly: bool,
) -> Method {
    let version = look.map(|look| look.attributes.version.as_ref());
    // Without a file the condition is that there is none, and needs no version.
    let has_condition = version.is_none_or(|it| it.is_some_and(|version| !version.is_weak));
    if may_use_conditions(capabilities, overwrites_directly) && has_condition {
        Method::Conditional
    } else if overwrites_directly {
        Method::Overwriting
    } else {
        Method::Renaming
    }
}

/// What is known after a call to the target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AfterCall {
    /// Read back what is there now.
    ReadBack,
    /// Begin again with a look: another version is there.
    Again,
    /// Leave the target alone.
    Stop(Status),
}

/// Decides after a request that was to put the new file in its place.
#[must_use]
pub fn after_write(result: Result<(), TargetError>) -> AfterCall {
    match result {
        // The target says that it has the file. It still has to prove it
        // (SYNC-27). Without an answer, nobody knows (SYNC-29b).
        Ok(()) | Err(TargetError::Unknown) => AfterCall::ReadBack,
        Err(error) => after_error(error),
    }
}

/// Decides after the new file was deleted while nobody knew whether it had taken
/// the place of the old one (SYNC-29b).
///
/// This settles the question. What is deleted cannot be renamed any more, not
/// even by a request that is still on its way.
#[must_use]
pub fn after_withdrawal(result: Result<(), TargetError>) -> AfterCall {
    match result {
        Ok(()) => AfterCall::Again,
        // It has its new name already. Or the deletion is not certain either.
        Err(TargetError::Missing | TargetError::Unknown) => AfterCall::ReadBack,
        Err(error) => after_error(error),
    }
}

/// Decides after a call has failed that changes nothing at the target.
#[must_use]
pub fn after_error(error: TargetError) -> AfterCall {
    AfterCall::Stop(match error {
        // Somebody has replaced or deleted the file since the last look.
        TargetError::Changed | TargetError::Missing => return AfterCall::Again,
        TargetError::NotReachable => Status::NotReachable,
        TargetError::Certificate => Status::Confirm(Question::Certificate),
        TargetError::Cancelled => Status::Cancelled,
        TargetError::Busy(_)
        | TargetError::SignInRefused
        | TargetError::Unprotected
        | TargetError::NotAllowed
        | TargetError::Full
        | TargetError::NoFolder
        | TargetError::CannotRename
        | TargetError::TooLarge
        | TargetError::Unknown
        | TargetError::Refused => Status::Failed(Problem::Target(error)),
    })
}

/// What can be done for a target while the database is locked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BeforeLook {
    /// Nothing is pending. The target is not even asked.
    Nothing,
    /// Take a look at the target.
    Look,
    /// Only the user can go on.
    Stop(Status),
}

/// Decides whether a working copy can be sent without a merge (SYNC-07).
///
/// It has to include the file that is known to be at the target. If somebody has
/// put back an older one from a backup, it would replace the newer state there.
/// If nothing is known, for example because the program ended between saving the
/// file and the configuration, the user has to unlock the database as well.
#[must_use]
pub fn before_look_while_locked(known: &Known, working_copy: Checksum) -> BeforeLook {
    if !known.is_pending(working_copy) {
        BeforeLook::Nothing
    } else if known.includes == Some(working_copy) {
        BeforeLook::Look
    } else {
        BeforeLook::Stop(Status::Locked)
    }
}

/// What follows from the content of the target while the database is locked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LockedLoad {
    /// The working copy is there already.
    UpToDate,
    /// It is the known version, or it was sent from here and has arrived, perhaps only
    /// in part. All of this is in the working copy. Write.
    Write,
    /// It has to be merged.
    Stop(Status),
}

/// Decides by the content of a file while the database is locked (SYNC-07).
/// `is_rest` says whether it is certainly cut off and was sent from here, see
/// [`Known::has_sent_rest`].
#[must_use]
pub fn after_load_while_locked(
    loaded: Checksum,
    is_rest: bool,
    known: &Known,
    working_copy: Checksum,
) -> LockedLoad {
    let fingerprint = known.fingerprint.as_ref().map(|it| it.checksum);
    if loaded == working_copy {
        LockedLoad::UpToDate
    } else if fingerprint == Some(loaded) || known.has_sent(loaded, working_copy) || is_rest {
        LockedLoad::Write
    } else {
        LockedLoad::Stop(Status::Locked)
    }
}
