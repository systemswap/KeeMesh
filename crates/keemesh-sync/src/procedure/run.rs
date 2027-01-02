//! One target on its way through a sync.

use super::{
    ATTEMPTS, Job, RESTARTS, Report,
    access::{Access, Halt, Seen, Step},
    leftovers, names,
    sending::{Basis, Sending, confirmed},
};
use crate::{
    decide::{
        AfterLoad, AfterLook, AfterOpen, Agreed, BeforeWrite, Method, about_clocks, after_load,
        after_look, after_open, because_of, before_write,
    },
    fingerprint::{Checksum, Fingerprint, Known, SaveMark, Sent},
    local::{Local, Opened, Revision, WorkingCopy},
    status::{Problem, Status},
    summary::Summary,
    target::{Control, Existing, Place},
};

/// The working copy, ready to be sent.
#[derive(Clone, Copy)]
pub(super) struct Sendable<'a> {
    pub(super) file: &'a [u8],
    pub(super) checksum: Checksum,
    pub(super) is_old_format: bool,
}

/// A target with everything that is known of it in this sync.
pub(super) struct Run<'t> {
    pub(super) access: Access<'t>,
    pub(super) known: Known,
    pub(super) agreed: Agreed,
    overwrites_directly: bool,
    state: State,
    /// The last version from this target that is in the open database.
    merged: Option<Merged>,
    /// How often a file was sent and has not arrived.
    attempts: u8,
    /// How often it was looked at again for another reason.
    restarts: u8,
    /// Whether a new file has waited too long for its place once.
    was_late: bool,
    has_written: bool,
    /// Whether one of these files was written without a check by the target.
    was_unchecked: bool,
}

enum State {
    /// It has to be looked at.
    Open,
    /// What is new there is in the open database. The rest waits until this is
    /// saved.
    Waiting(Waiting),
    /// It has everything that is in the working copy with this checksum.
    Done(Checksum),
    /// It is left alone.
    Stopped(Status),
}

/// Remembers what is about to be sent, see [`Local::about_to_send`].
pub(super) type Note<'a> = &'a mut dyn FnMut(&Sent) -> keemesh_core::Result<()>;

/// What happens after the working copy is saved.
#[derive(Clone)]
enum Waiting {
    /// There is no file yet.
    Create,
    /// This version is an older state of the working copy. It is replaced.
    Included(Basis),
    /// This version was merged, or it is what has arrived of a file from here. If
    /// the target lacks something, it is replaced.
    Merged(Basis),
    /// This version is damaged, and the user has agreed to replace it.
    SetAside(Basis),
}

struct Merged {
    checksum: Checksum,
    is_old_format: bool,
    is_target_behind: bool,
    is_target_incomplete: bool,
    revision: Revision,
}

impl<'t> Run<'t> {
    pub(super) fn new(job: Job<'t>, limit: u64, control: &'t dyn Control) -> Self {
        Self {
            access: Access::new(job.target, control, limit),
            known: job.known,
            agreed: job.agreed,
            overwrites_directly: job.overwrites_directly,
            state: State::Open,
            merged: None,
            attempts: 0,
            restarts: 0,
            was_late: false,
            has_written: false,
            was_unchecked: false,
        }
    }

    pub(super) fn is_open(&self) -> bool {
        matches!(self.state, State::Open)
    }

    pub(super) fn is_waiting(&self) -> bool {
        matches!(self.state, State::Waiting(_))
    }

    /// Takes what is new at the target into the open database.
    pub(super) fn collect<L: Local>(
        &mut self,
        local: &mut L,
        working_copy: WorkingCopy,
        summary: &mut Summary,
    ) {
        let result = self.try_collect(local, working_copy, summary);
        self.go_on(result);
    }

    /// Looks at the target, and decides what follows for this working copy.
    pub(super) fn look(&mut self, working_copy: Checksum) -> Step<(AfterLook, Option<Seen>)> {
        let seen = self.access.look_at_database()?;
        let now = self.access.control().now();
        let after = after_look(
            seen.as_ref().map(|seen| &seen.look),
            &self.known,
            working_copy,
            self.access.capabilities(),
            self.agreed,
            seen.as_ref().map_or(now, |seen| seen.at),
        );
        Ok((after, seen))
    }

    fn try_collect<L: Local>(
        &mut self,
        local: &mut L,
        working_copy: WorkingCopy,
        summary: &mut Summary,
    ) -> Step<State> {
        self.known.keep_sent_for(working_copy.checksum);
        let mut seen = match self.look(working_copy.checksum)? {
            (AfterLook::Load, Some(seen)) => seen,
            (AfterLook::Nothing, _) => return Ok(State::Done(working_copy.checksum)),
            (AfterLook::Stop(status), _) => return Err(Halt::Stop(status)),
            (AfterLook::Create | AfterLook::Load, _) => return Ok(State::Waiting(Waiting::Create)),
        };

        let file = self.access.load(&mut seen)?;
        let checksum = Checksum::of(&file);
        seen.fits &= !self
            .known
            .is_in_doubt(checksum, &seen.look, working_copy.checksum);
        let merged = self.merged.as_ref().map(|merged| merged.checksum);
        let after = after_load(checksum, &self.known, working_copy.checksum, merged);
        // The look has asked this already, unless the file seemed to be the known
        // one.
        if after != AfterLoad::UpToDate
            && let Some(status) = about_clocks(&seen.look, self.agreed, seen.at)
        {
            return Err(Halt::Stop(status));
        }
        let basis = Basis { seen, checksum };
        match after {
            AfterLoad::UpToDate => {
                self.note_up_to_date(basis, working_copy);
                Ok(State::Done(working_copy.checksum))
            }
            AfterLoad::Included => Ok(State::Waiting(Waiting::Included(basis))),
            AfterLoad::Merged => Ok(State::Waiting(Waiting::Merged(basis))),
            AfterLoad::Open => {
                let mark = SaveMark::of(&file);
                let is_rest = self.known.has_sent_rest(&file, working_copy.checksum)
                    || (mark.is_some() && mark == working_copy.mark);
                let opened = local.open(file, self.access.control());
                self.merge(local, opened, basis, is_rest, summary)
            }
        }
    }

    /// Merges a version if that is allowed.
    fn merge<L: Local>(
        &mut self,
        local: &mut L,
        opened: keemesh_core::Result<Opened<L::Version>>,
        basis: Basis,
        is_rest: bool,
        summary: &mut Summary,
    ) -> Step<State> {
        let now = self.access.control().now();
        let latest = opened.as_ref().map(|opened| opened.latest_change);
        let capabilities = self.access.capabilities();
        let after = after_open(latest, is_rest, capabilities, self.agreed, now);
        let opened = match (after, opened) {
            (AfterOpen::Merge, Ok(opened)) => opened,
            (AfterOpen::SetAside, _) => return Ok(State::Waiting(Waiting::SetAside(basis))),
            (AfterOpen::Replace, _) => {
                // Nothing of it is merged, so the target lacks everything.
                self.merged = None;
                return Ok(State::Waiting(Waiting::Merged(basis)));
            }
            (AfterOpen::Stop(status), _) => return Err(Halt::Stop(status)),
            (AfterOpen::Merge, Err(error)) => return Err(Halt::Stop(because_of(&error))),
        };
        let adopted = local.adopt(opened.version);
        let adopted = adopted.map_err(|error| Halt::Stop(because_of(&error)))?;
        summary.add(&adopted);
        self.merged = Some(Merged {
            checksum: basis.checksum,
            is_old_format: opened.is_old_format,
            is_target_behind: adopted.is_target_behind,
            is_target_incomplete: adopted.is_target_incomplete,
            revision: adopted.revision,
        });
        Ok(State::Waiting(Waiting::Merged(basis)))
    }

    /// The content at the target is known, and nothing is pending.
    pub(super) fn note_up_to_date(&mut self, basis: Basis, working_copy: WorkingCopy) {
        let is_old_format = if basis.checksum == working_copy.checksum {
            working_copy.is_old_format
        } else {
            let fingerprint = self.known.fingerprint.as_ref();
            fingerprint.is_some_and(|fingerprint| fingerprint.is_old_format)
        };
        self.note_synced(basis, is_old_format, working_copy.checksum);
    }

    /// The working copy `after` has taken the place of `before` and has everything
    /// that was in it. This counts for every target, also for one that is done: it
    /// may have to be written once more because of another one.
    pub(super) fn note_save(&mut self, before: Checksum, after: Checksum) {
        self.known.note_save(before, after);
    }

    /// Sends the working copy, if the target waits for it and lacks something.
    /// `revision` is the state of the database that is in it.
    pub(super) fn distribute(&mut self, copy: Sendable<'_>, revision: Revision, note: Note<'_>) {
        let State::Waiting(waiting) = &self.state else {
            return;
        };
        let waiting = waiting.clone();
        let result = self.try_distribute(waiting, copy, revision, note);
        self.go_on(result.map(|()| State::Done(copy.checksum)));
    }

    fn try_distribute(
        &mut self,
        waiting: Waiting,
        copy: Sendable<'_>,
        revision: Revision,
        note: Note<'_>,
    ) -> Step<()> {
        let basis = match waiting {
            Waiting::Create => None,
            Waiting::SetAside(basis) => {
                self.set_aside(&basis)?;
                None
            }
            Waiting::Included(basis) => {
                self.replace_included(&basis, copy, false, note)?;
                self.note_sent(copy, revision);
                return Ok(());
            }
            Waiting::Merged(basis) => {
                // It lacks something also if anything was added to the database
                // since this version was merged: from another target or by the
                // user.
                //
                // What another program leaves out with every save is asked for only
                // until this working copy has been there. Two versions of the same
                // second are such a case: what the user has entered would otherwise
                // be on this device alone, and the target would count as synced.
                let merged = self.merged.as_ref();
                let is_pending = self.known.is_pending(copy.checksum);
                let needs_file = merged.is_none_or(|it| {
                    it.is_target_behind
                        || it.revision != revision
                        || it.is_target_incomplete && is_pending
                });
                let is_old_format = merged.is_some_and(|merged| merged.is_old_format);
                match self.may_write(needs_file, is_old_format, copy) {
                    BeforeWrite::Write => Some(basis),
                    BeforeWrite::Nothing => {
                        self.note_synced(basis, is_old_format, copy.checksum);
                        return Ok(());
                    }
                    BeforeWrite::Stop(status) => {
                        self.note_merged(basis, is_old_format, copy.checksum);
                        return Err(Halt::Stop(status));
                    }
                }
            }
        };
        self.send(basis.as_ref(), copy, note)?;
        self.note_sent(copy, revision);
        Ok(())
    }

    /// The target has the working copy now, so this needs no merge.
    fn note_sent(&mut self, copy: Sendable<'_>, revision: Revision) {
        self.merged = Some(Merged {
            checksum: copy.checksum,
            is_old_format: copy.is_old_format,
            is_target_behind: false,
            is_target_incomplete: false,
            revision,
        });
    }

    /// Replaces the file of the target, whose content is `basis`, by a working copy
    /// that certainly includes it (SYNC-07). Nothing has to be merged for that. It is
    /// the known file, or one that was sent from here. `is_rest` says whether only a
    /// part of it has arrived.
    ///
    /// Whether the file lacks anything is not asked: nobody has looked into it.
    pub(super) fn replace_included(
        &mut self,
        basis: &Basis,
        copy: Sendable<'_>,
        is_rest: bool,
        note: Note<'_>,
    ) -> Step<()> {
        let fingerprint = self.known.fingerprint.as_ref();
        let known = fingerprint.filter(|it| it.checksum == basis.checksum);
        let is_included = known.is_some() && self.known.includes == Some(copy.checksum)
            || self.known.has_sent(basis.checksum, copy.checksum);
        if !is_included && !is_rest {
            // The next look finds out what has to be merged.
            return Err(Halt::Restart);
        }
        let is_old_format = known.is_some_and(|it| it.is_old_format);
        match self.may_write(true, is_old_format, copy) {
            BeforeWrite::Stop(status) => Err(Halt::Stop(status)),
            BeforeWrite::Nothing | BeforeWrite::Write => self.send(Some(basis), copy, note),
        }
    }

    /// The working copy includes the file `basis`.
    ///
    /// Whether the file has everything as well is not known. That a working copy
    /// had arrived earlier does not count any more: it was in another file.
    fn note_merged(&mut self, basis: Basis, is_old_format: bool, working_copy: Checksum) {
        self.known.fingerprint = Some(Fingerprint {
            look: basis.seen.look,
            seen_at: basis.seen.fits.then_some(basis.seen.at),
            checksum: basis.checksum,
            is_old_format,
        });
        self.known.includes = Some(working_copy);
        self.known.arrived = None;
    }

    /// The same, and the file has everything that is in the working copy.
    fn note_synced(&mut self, basis: Basis, is_old_format: bool, working_copy: Checksum) {
        self.note_merged(basis, is_old_format, working_copy);
        self.known.arrived = Some(working_copy);
        self.known.sent = None;
    }

    fn may_write(&self, needs_file: bool, is_old_format: bool, copy: Sendable<'_>) -> BeforeWrite {
        before_write(
            needs_file,
            is_old_format,
            copy.is_old_format,
            self.access.capabilities(),
            self.agreed,
        )
    }

    /// Sends the working copy and remembers it after the proof that it has
    /// arrived.
    pub(super) fn send(
        &mut self,
        basis: Option<&Basis>,
        copy: Sendable<'_>,
        note: Note<'_>,
    ) -> Step<()> {
        let sending = Sending {
            file: copy.file,
            checksum: copy.checksum,
            overwrites_directly: self.overwrites_directly,
        };
        // Before it happens: whatever goes wrong from here on, the next look can find
        // a part of this file.
        self.known.note_sending(copy.file, copy.checksum);
        if let Some(sent) = &self.known.sent {
            note(sent).map_err(|error| Halt::Stop(because_of(&error)))?;
        }
        let (seen, method) = sending.send(&mut self.access, basis)?;
        self.has_written = true;
        self.was_unchecked |= method != Method::Conditional;
        let basis = Basis {
            seen,
            checksum: copy.checksum,
        };
        self.note_synced(basis, copy.is_old_format, copy.checksum);
        leftovers::remove(&mut self.access);
        Ok(())
    }

    /// Moves a damaged file out of the way. It is not deleted: somebody may
    /// still get something out of it (SYNC-29a).
    ///
    /// It is loaded a second time before. It may have been damaged only on the
    /// way here, or another device was still writing it.
    ///
    /// If the answer is lost, the work at this target ends. The request could
    /// still happen later and move the new file away, and nothing calls it back.
    fn set_aside(&mut self, basis: &Basis) -> Step<()> {
        let access = &mut self.access;
        confirmed(access, basis)?;
        let name = names::set_aside(&access.name(), access.control().now());
        let result = access.rename(Place::Database, Place::Beside(&name), Existing::Keep);
        access.ask(|_, _| result)?;
        // The user has agreed to a new file. If it does not get there now, that
        // still holds for the next attempt.
        self.agreed.create_again = true;
        Ok(())
    }

    /// Looks at the target once more if it was done with another working copy
    /// than this one.
    pub(super) fn reopen_unless(&mut self, checksum: Checksum) {
        let is_behind = matches!(self.state, State::Done(done) if done != checksum);
        if is_behind {
            self.restarts = self.restarts.saturating_add(1);
            self.state = if self.restarts > RESTARTS {
                State::Stopped(Status::Pending)
            } else {
                State::Open
            };
        }
    }

    fn go_on(&mut self, result: Step<State>) {
        self.state = match result {
            Ok(state) => state,
            Err(Halt::Stop(status)) => State::Stopped(status),
            Err(Halt::Restart) => {
                self.restarts = self.restarts.saturating_add(1);
                if self.restarts > RESTARTS {
                    State::Stopped(Status::Failed(Problem::TooManyChanges))
                } else {
                    State::Open
                }
            }
            // Something keeps this device from its work, such as sleep.
            Err(Halt::TooLate) if self.was_late => State::Stopped(Status::Pending),
            Err(Halt::TooLate) => {
                self.was_late = true;
                State::Open
            }
            Err(Halt::Failed(problem)) => {
                self.attempts = self.attempts.saturating_add(1);
                if self.attempts >= ATTEMPTS {
                    State::Stopped(Status::Failed(problem))
                } else {
                    State::Open
                }
            }
        };
    }

    /// Goes on after a step that needs no save, for a locked database.
    pub(super) fn go_on_locked(&mut self, result: Step<()>, copy: Sendable<'_>) {
        self.go_on(result.map(|()| State::Done(copy.checksum)));
    }

    pub(super) fn report(self) -> Report {
        Report {
            status: match self.state {
                State::Done(_) => Status::Synced,
                State::Stopped(status) => status,
                // The working copy could not be read or saved.
                State::Open | State::Waiting(_) => Status::Failed(Problem::WorkingCopy),
            },
            known: self.known,
            has_written: self.has_written,
            was_unchecked: self.was_unchecked,
        }
    }
}
