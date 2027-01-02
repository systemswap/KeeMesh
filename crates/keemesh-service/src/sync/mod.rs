//! Bringing an open database and its sync targets together (SYNC-01 to SYNC-33).
//!
//! The crate `keemesh-sync` knows the procedure. Here is what it needs from this
//! program, and when it runs.
//!
//! # Who does what
//!
//! A sync takes seconds or minutes, and the user goes on working. Three threads
//! share the work, and none of them waits for another one without an end:
//!
//! * The user interface owns the [`Session`](crate::Session). It lends it to a
//!   sync for moments, see [`Visit`].
//! * A [`SyncJob`] runs in a thread of its own. It loads, derives keys, opens,
//!   merges, saves and sends.
//! * Every target in the file system has a thread for the calls that can hang,
//!   see `local_path`.
//!
//! # What happens to changes
//!
//! A sync saves before anything else, and once more what it has merged. Both
//! times the file gets everything that is in memory, also what the user has not
//! saved yet: a file with only a part of it cannot be made, and the result of a
//! merge has to be on the medium before a target gets it. With automatic saving
//! switched off (DB-08a), a sync therefore never starts by itself as long as
//! something is not saved, see [`Schedule`]; "Sync now" saves.
//!
//! # The end at any moment
//!
//! Locking, hiding, discarding and closing cancel the sync. It gets no further
//! visit and its result is not taken over. The program can also just end. In
//! both cases the working copy is complete, the target has a complete file, and
//! what is remembered of the target is what was proven earlier. The next sync
//! looks at the target and finds out how it really is.
//!
//! The result is stored in this order: working copy, target, configuration. If
//! the program ends in between, the configuration says less than is true, and
//! never more.

mod catch_up;
mod changes;
mod job;
mod merge;
mod place;
mod result;
mod rules;
mod schedule;
mod server;
mod server_entry;
mod server_folders;
mod server_setup;
mod side;
mod sign_ins;
mod stop;
mod target;
mod visit;

#[cfg(test)]
mod tests;

pub(crate) use self::merge::{MergeResult, merge as merge_contents};
pub use self::{
    catch_up::CatchUpJob,
    job::{SyncJob, SyncRequest},
    place::{CheckedPlace, Expected, PlaceJob},
    result::{FollowUp, SyncDone, SyncResult, TargetResult, TargetState},
    rules::{NetworkRules, NoRules},
    schedule::{AFTER_SAVE, LOCK_WAITS_AT_MOST, LOOK_AGAIN_AFTER, RETRIES, Schedule, Scope},
    server::{Addresses, ServerKind, ServerPlace},
    server_entry::{EntryField, EntryProblem, ServerEntry},
    server_folders::{ServerBrowser, ServerFolder, ServerItem, ends_the_way},
    server_setup::{Concern, SeenCertificate, ServerSetup, SetupError, look_at_certificate},
    sign_ins::SignIns,
    target::{SyncTarget, TargetId, TargetPlace},
    visit::{SessionOwner, Visit},
};

/// What a sync reports, from the crate that knows the procedure.
pub use keemesh_sync::{
    decide::Agreed,
    status::{Problem, Question, Status},
    summary::Summary,
    target::{Moment, TargetError},
    tls::{Certificate, CertificateFingerprint, Party},
};
