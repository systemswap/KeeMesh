//! The sync targets of a database, and what is remembered of them (CFG-07).
//!
//! Everything here is less than the truth in case of doubt. The configuration is
//! written after the database and after the target, so it can be older than
//! both, and a user can put back an old one. What is missing or makes no sense
//! counts as "nothing is known": the next sync loads the file and compares.

use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use keemesh_core::model::Uuid;
use keemesh_sync::{
    decide::Agreed,
    fingerprint::{Checksum, Fingerprint, Known},
    target::{Attributes, Look},
};

use super::{Config, Notes};
use crate::{
    Session, SessionState,
    error::Result,
    storage::{Journal, Replacement},
    sync::{
        CheckedPlace, Expected, ServerPlace, Status, SyncResult, SyncTarget, TargetError, TargetId,
        TargetPlace, TargetState,
    },
};

/// How long changes may wait before the user is told clearly (SYNC-31).
pub const PENDING_AT_MOST: Duration = Duration::from_secs(24 * 60 * 60);

/// A sync target of a database on this device.
#[derive(Debug, Clone)]
pub struct Target {
    pub(super) id: TargetId,
    pub(super) place: TargetPlace,
    /// Whether the file is overwritten directly, for a target that cannot rename
    /// files (SYNC-26b).
    pub overwrites_directly: bool,
    /// The user has agreed once and for all that the clock of this target is
    /// wrong (SYNC-24).
    pub allows_other_clock: bool,
    /// The user has agreed that a file of version 3 there becomes one of version
    /// 4 (KDBX-02a).
    pub allows_conversion: bool,
    pub(super) mount_point: Option<PathBuf>,
    pub(super) known: Known,
    pub(super) status: Option<String>,
    pub(super) last: Option<SystemTime>,
}

impl Target {
    fn new(id: TargetId, place: TargetPlace) -> Self {
        Self {
            id,
            place,
            overwrites_directly: false,
            allows_other_clock: false,
            allows_conversion: false,
            mount_point: None,
            known: Known::default(),
            status: None,
            last: None,
        }
    }

    /// Which target it is.
    #[must_use]
    pub fn id(&self) -> TargetId {
        self.id
    }

    /// Where its file is. A target for another place is another target.
    #[must_use]
    pub fn place(&self) -> &TargetPlace {
        &self.place
    }

    /// The [code](TargetState::code) of its state (SYNC-30), or `None` before
    /// the first sync.
    ///
    /// It is the state after the last sync. After a save, "synced" becomes
    /// "pending" (SYNC-11). Every other state stays, because it says why the
    /// changes have not arrived.
    #[must_use]
    pub fn status(&self) -> Option<&str> {
        self.status.as_deref()
    }

    /// When it was in sync the last time.
    #[must_use]
    pub fn last_synced(&self) -> Option<SystemTime> {
        self.last
    }

    fn note_user_has_acted(&mut self) {
        if self.status.is_some() {
            self.status = Some(Status::Pending.code().to_owned());
        }
    }

    /// Notes what the working copy has replaced. Everything stays true whatever
    /// has happened since then, so this may come late and more than once.
    fn follow(&mut self, journal: Option<&Journal>) {
        for replacement in journal.into_iter().flat_map(Journal::replacements) {
            let Replacement { before, after } = replacement;
            self.known.note_save(before, after);
        }
    }

    /// Whether this working copy has changes that are not known to have arrived.
    /// The state says so from now on.
    fn note_pending(&mut self, working_copy: Checksum) -> bool {
        let is_pending = self.known.is_pending(working_copy);
        if is_pending && self.status.as_deref() == Some(Status::Synced.code()) {
            self.status = Some(Status::Pending.code().to_owned());
        }
        is_pending
    }
}

impl Config {
    /// The sync targets of a database, in their order.
    #[must_use]
    pub fn targets(&self, database: &Path) -> &[Target] {
        self.notes.get(database).map_or(&[], |notes| &notes.targets)
    }

    /// The files at the sync targets of all databases that a path of this device
    /// leads to.
    pub(crate) fn local_targets(&self) -> Vec<PathBuf> {
        let targets = self.notes.values().flat_map(|notes| &notes.targets);
        let paths = targets.filter_map(|target| target.place.path());
        paths.map(Path::to_owned).collect()
    }

    /// Whether a target of any database has its password under this identifier in
    /// the store of the system. The settings of a database can have been copied for
    /// a file beside it.
    #[must_use]
    pub fn uses_secret(&self, secret: Uuid) -> bool {
        let mut targets = self.notes.values().flat_map(|notes| &notes.targets);
        targets.any(|target| {
            let server = target.place.server();
            server.is_some_and(|server| server.secret == Some(secret))
        })
    }

    /// Adds a target. Its file need not exist yet (SYNC-32). Nothing is done with
    /// it before the next sync.
    ///
    /// If it is a former file of the database, it is one no longer: the user has
    /// decided what it is used for.
    ///
    /// # Errors
    ///
    /// [`keemesh_core::Error::NoRandomNumbers`].
    pub fn add_target(&mut self, database: &Path, place: TargetPlace) -> Result<TargetId> {
        let id = TargetId(Uuid::new_random()?);
        let notes = self.notes_of(database);
        if let Some(path) = place.path() {
            notes.forget_former_at(path);
        }
        notes.targets.push(Target::new(id, place));
        Ok(id)
    }

    /// Adds a target at a place that was looked at, from
    /// [`PlaceJob::run`](crate::sync::PlaceJob::run).
    ///
    /// A database that the user has chosen exists. If it is gone before the first
    /// sync has read it, it is missing like one that was synced already, and is
    /// not created without asking (SYNC-32a).
    ///
    /// # Errors
    ///
    /// Those of [`Config::add_target`].
    pub fn add_checked_target(
        &mut self,
        database: &Path,
        checked: CheckedPlace,
    ) -> Result<TargetId> {
        let id = self.add_target(database, checked.place)?;
        self.change_target(database, id, |target| {
            target.mount_point = checked.mount_point;
            target.overwrites_directly = checked.overwrites_directly;
            if checked.expected == Expected::Database {
                target.known.fingerprint = Some(unread_file());
            }
        });
        Ok(id)
    }

    /// Changes the settings of a target.
    pub fn change_target(
        &mut self,
        database: &Path,
        id: TargetId,
        change: impl FnOnce(&mut Target),
    ) {
        let targets = &mut self.notes_of(database).targets;
        if let Some(target) = targets.iter_mut().find(|target| target.id == id) {
            change(target);
        }
    }

    /// Changes what is known of the server of a target: the user, the certificate,
    /// or where the password is. It is the same file as before.
    ///
    /// If the server has refused the login or has shown another certificate, that
    /// is over: the user has acted (NET-14, NET-24).
    pub fn change_server(
        &mut self,
        database: &Path,
        id: TargetId,
        change: impl FnOnce(&mut ServerPlace),
    ) {
        self.change_target(database, id, |target| {
            let TargetPlace::Server(server) = &mut target.place else {
                return;
            };
            let before = server.clone();
            change(server);
            // Where the password is kept says nothing about whether it is right.
            let is_new = ServerPlace {
                secret: before.secret,
                ..server.clone()
            } != before;
            if is_new {
                target.note_user_has_acted();
            }
        });
    }

    /// The user has entered the password for a target once more, so the server may
    /// be asked again (NET-24).
    pub fn note_new_password(&mut self, database: &Path, id: TargetId) {
        self.change_target(database, id, Target::note_user_has_acted);
    }

    /// Forgets a target. Its file stays (DB-10).
    pub fn remove_target(&mut self, database: &Path, id: TargetId) {
        let notes = self.notes_of(database);
        notes.targets.retain(|target| target.id != id);
    }

    /// The targets for the next sync of an open database, or of a locked one that
    /// was not open since the start of the program.
    #[must_use]
    pub fn sync_targets(&self, session: &Session) -> Vec<SyncTarget> {
        let targets = self.targets(session.path()).iter().cloned();
        let targets = targets.map(|mut target| {
            target.follow(session.journal());
            SyncTarget {
                id: target.id,
                place: target.place,
                agreed: Agreed {
                    other_clock: target.allows_other_clock,
                    conversion: target.allows_conversion,
                    ..Agreed::default()
                },
                overwrites_directly: target.overwrites_directly,
                is_refused: target.status.as_deref() == Some(TargetError::SignInRefused.code()),
                known: target.known,
                mount_point: target.mount_point,
            }
        });
        targets.collect()
    }

    /// Remembers what a sync has found out, from [`Session::synced`]. It has to be written then, after the database.
    pub fn note_sync(&mut self, session: &Session, result: &SyncResult, now: SystemTime) {
        let notes = self.notes_of(session.path());
        for result in &result.targets {
            let target = notes.targets.iter_mut().find(|it| it.id == result.id);
            // The user may have removed it in the meantime.
            let Some(target) = target else {
                continue;
            };
            target.known.clone_from(&result.known);
            target.mount_point.clone_from(&result.mount_point);
            target.status = Some(result.state.code().to_owned());
            if result.state == TargetState::Asked(Status::Synced) {
                target.last = Some(now);
            }
        }
        // The user may have saved while the sync was running. Nobody has done so
        // in a locked database, but another program may have changed the file
        // since it was open.
        let present = session.journal().map(Journal::present);
        let present = match session.state() {
            SessionState::Locked => result.working_copy.or(present),
            SessionState::Open | SessionState::Hidden => present,
        };
        self.note_working_copy(session, present, now);
    }

    /// Remembers what a sync is about to send (SYNC-26). After every
    /// [`Session::receive`]; if this returns `true`, the configuration has to be
    /// written at once.
    ///
    /// The end of the sync would be too late: nobody waits for it if the user locks the
    /// database meanwhile or if the program ends.
    pub fn note_sending(&mut self, session: &mut Session) -> bool {
        let sending = session.take_sending();
        if sending.is_empty() {
            return false;
        }
        let notes = self.notes_of(session.path());
        for (id, sent) in sending {
            if let Some(target) = notes.targets.iter_mut().find(|it| it.id == id) {
                target.known.sent = Some(sent);
            }
        }
        true
    }

    /// Remembers what was saved, for every target (SYNC-11). After every end of a
    /// [`crate::SaveJob`]; the configuration has to be written then.
    ///
    /// If this is forgotten or comes too late, nothing gets lost: the changes
    /// wait until the database is unlocked, and are merged then.
    pub fn note_saves(&mut self, session: &Session, now: SystemTime) {
        let present = session.journal().map(Journal::present);
        self.note_working_copy(session, present, now);
    }

    fn note_working_copy(&mut self, session: &Session, present: Option<Checksum>, now: SystemTime) {
        let notes = self.notes_of(session.path());
        let mut has_arrived = notes.targets.is_empty();
        for target in &mut notes.targets {
            target.follow(session.journal());
            has_arrived |= present.is_some_and(|present| !target.note_pending(present));
        }
        if has_arrived {
            notes.pending_since = None;
        } else if present.is_some() {
            // If the clock was wrong before, it counts from now on.
            let since = notes.pending_since.unwrap_or(now);
            notes.pending_since = Some(since.min(now));
        }
    }

    /// Whether an open database has saved changes that have not arrived at every
    /// target. Then one more sync runs before it is locked or closed (SYNC-02),
    /// see [`crate::sync::LOCK_WAITS_AT_MOST`].
    #[must_use]
    pub fn is_pending(&self, session: &Session) -> bool {
        let Some(present) = session.journal().map(Journal::present) else {
            return false;
        };
        let targets = self.targets(session.path()).iter();
        let mut known = targets.map(|target| &target.known);
        known.any(|known| known.is_pending(present))
    }

    /// Since when a database has changes that have not arrived at any target
    /// (SYNC-31). `None` if they have, or if there is no target.
    ///
    /// The user interface asks when a database is opened, and tells the user if
    /// it is longer than [`PENDING_AT_MOST`].
    #[must_use]
    pub fn pending_since(&self, database: &Path) -> Option<SystemTime> {
        self.notes.get(database)?.pending_since
    }
}

impl Notes {
    /// The notes for a file that a session goes on with. The old one still has
    /// its own state, and nothing is known about what the new one has of the
    /// targets.
    pub(super) fn for_file_beside(&self) -> Self {
        let mut targets = self.targets.clone();
        for target in &mut targets {
            target.known.arrived = None;
            target.known.includes = None;
            target.known.sent = None;
            if target.status.as_deref() == Some(Status::Synced.code()) {
                target.status = Some(Status::Pending.code().to_owned());
            }
        }
        Self {
            // The tree looks as before.
            expanded: self.expanded.clone(),
            // It has the same content, of which the user has heard.
            finding: self.finding,
            targets,
            pending_since: self.pending_since,
            // It is the same database, and the user goes on with it.
            may_convert: self.may_convert,
            ..Self::default()
        }
    }
}

/// What is known of a file that is there and that nobody has read yet. It has no
/// attribute, so it proves nothing: the file is loaded and compared whatever it
/// looks like.
fn unread_file() -> Fingerprint {
    Fingerprint {
        look: Look {
            attributes: Attributes {
                size: None,
                modified: None,
                changed: None,
                id: None,
                version: None,
            },
            clock: None,
        },
        seen_at: None,
        checksum: Checksum::from_bytes([0; 32]),
        is_old_format: false,
    }
}

/// Whether changes have waited so long that the user has to know (SYNC-31).
#[must_use]
pub fn is_overdue(pending_since: Option<SystemTime>, now: SystemTime) -> bool {
    let waited = pending_since.and_then(|since| now.duration_since(since).ok());
    waited.is_some_and(|waited| waited > PENDING_AT_MOST)
}
