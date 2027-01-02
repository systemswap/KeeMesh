//! The open database and its working copy, as the procedure sees them.

use std::{cell::Cell, io, path::PathBuf, sync::Arc};

use keemesh_core::{
    crypto::{self, Control as _},
    kdbx::{Confirmed, Limits, LockedFile},
};
use keemesh_sync::{
    fingerprint::{Checksum, SaveMark, Sent},
    local::{Adopted, Local, Opened, Revision, Saved, WorkingCopy, WorkingCopyFailed},
    summary::Summary,
    target::Control,
};

use super::{TargetId, changes::latest_change, visit::Visitor};
use crate::{
    JobControl, SaveReport, Session,
    error::{Error, Result},
    foreign::Version,
    keys::KeyRing,
    storage::{Accepted, Latest, OnMedium, Step, StepWatch, StoredFile, Written},
};

/// How often the working copy is looked at again if another program changes it
/// all the time.
const ROUNDS: u32 = 5;

/// How often a merge begins again because the user has changed something while it
/// was calculated. After that it is done while the user waits, which takes a
/// moment, so that it comes to an end.
const MERGES: u32 = 3;

pub(super) struct Side<'o> {
    pub(super) visitor: Visitor<'o>,
    pub(super) file: Arc<Latest<StoredFile>>,
    /// The name of the working copy when the sync began.
    pub(super) path: PathBuf,
    pub(super) keys: Arc<KeyRing>,
    pub(super) confirmed: Confirmed,
    pub(super) watch: Arc<StepWatch>,
    pub(super) notes: Notes,
    /// The targets that are asked, in their order.
    pub(super) targets: Vec<TargetId>,
}

/// What the procedure does not hear of.
#[derive(Debug, Default)]
pub(super) struct Notes {
    /// What came from another program that has changed the working copy.
    pub(super) summary: Summary,
    pub(super) saved: Option<SaveReport>,
    /// Why the last attempt to read or save the working copy has failed.
    pub(super) problem: Option<Error>,
    /// The working copy as it was seen last.
    pub(super) working_copy: Option<Checksum>,
}

/// What was found when the working copy was brought up to date.
enum Found {
    /// It has everything up to this state of the database.
    Complete { file: Vec<u8>, revision: u64 },
    /// Another program has written this.
    Foreign(Vec<u8>),
    /// It is gone, and the state has to be written once more.
    Missing,
    /// Something has changed in between.
    Again,
}

impl Side<'_> {
    fn control(&self) -> &JobControl {
        &self.visitor.control
    }

    /// Makes sure that the working copy on the medium has everything that is in
    /// the database, and everything that another program has written into it
    /// (DB-09).
    ///
    /// # Errors
    ///
    /// * [`Error::Changed`] if the file has got another name since the sync
    ///   began, or if another program does not stop to change it. A save beside
    ///   the file is one of the user, and the next sync takes the new file.
    /// * [`Error::OldFormat`] if the file is of version 3 and the user has not
    ///   agreed to convert it,
    /// * the errors of the core, [`Error::Read`] and [`Error::Write`].
    pub(super) fn settle(&mut self) -> Result<Saved> {
        let result = self.try_to_settle();
        self.notes.problem = result.as_ref().err().cloned();
        if let Ok(saved) = &result {
            self.notes.working_copy = Some(Checksum::of(&saved.file));
        }
        result
    }

    fn try_to_settle(&mut self) -> Result<Saved> {
        let mut is_missing = false;
        for _ in 0..ROUNDS {
            let state = self.visitor.visit(Session::snapshot)??;
            let has_state = self.file.has(state.revision);
            let data = if is_missing || !has_state {
                Some(state.content.to_file()?)
            } else {
                None
            };
            drop(state.content);
            is_missing = false;
            match self.bring_up_to_date(state.revision, data.as_deref())? {
                Found::Complete { file, revision } => {
                    let note = move |session: &mut Session| session.note_written(revision);
                    self.visitor.visit(note)?;
                    return Ok(Saved {
                        is_old_format: is_old_format(&file)?,
                        file,
                        revision: Revision(revision),
                    });
                }
                Found::Foreign(file) => self.take_in(file)?,
                Found::Missing => is_missing = true,
                Found::Again => {}
            }
        }
        Err(Error::Changed)
    }

    /// Reads the working copy, and writes it if it lacks the state with this
    /// number. `data` is the file of this state, unless it seemed not to be
    /// needed. Nobody else writes at the same time.
    fn bring_up_to_date(&mut self, revision: u64, data: Option<&[u8]>) -> Result<Found> {
        let limit = Limits::DESKTOP.file_size;
        let is_stopped = Cell::new(false);
        // As for every other save: after the renaming it is too late to stop.
        let watch = |step| {
            let is_over = self.file.is_given_up() || self.control().is_cancelled();
            if step != Step::FlushFolder && is_over {
                is_stopped.set(true);
                return Err(io::ErrorKind::Interrupted.into());
            }
            (self.watch)(step)
        };
        let of_write = |error: io::Error| {
            if is_stopped.get() {
                cancelled()
            } else {
                Error::write(&error)
            }
        };
        let read = |file: &StoredFile| file.on_medium(limit).map_err(|error| Error::read(&error));
        let (found, saved) = self.file.settle(|file, written| -> Result<_> {
            if file.path() != self.path {
                return Err(Error::Changed);
            }
            match read(file)? {
                OnMedium::Foreign(content) => return Ok((Found::Foreign(content), None)),
                OnMedium::Known(content) => {
                    if is_old_format(&content)? && !file.journal().may_convert() {
                        return Err(Error::OldFormat);
                    }
                    if *written >= revision {
                        // The session has just merged it, and only a newer state than
                        // this one has all of it. Sent to a target, the file would take
                        // from there what was merged in this sync.
                        if file.is_behind() {
                            return Ok((Found::Again, None));
                        }
                        let revision = *written;
                        let file = content;
                        return Ok((Found::Complete { file, revision }, None));
                    }
                }
                // A newer state was there, and this one lacks something.
                OnMedium::Missing if *written > revision => return Ok((Found::Again, None)),
                OnMedium::Missing => {}
            }
            let Some(data) = data else {
                return Ok((Found::Missing, None));
            };
            let result = file.write_if_known(data, &watch).map_err(of_write)?;
            let report = match result {
                None => return Ok((Found::Again, None)),
                Some(Written::Recreated) => SaveReport::Recreated,
                Some(_) => SaveReport::Done,
            };
            *written = revision;
            // What is sent is what the medium gives back (SYNC-26a).
            let found = match read(file)? {
                OnMedium::Known(file) => Found::Complete { file, revision },
                _ => Found::Again,
            };
            Ok((found, Some(report)))
        })?;
        // That it was gone stays worth a message after another save.
        if saved.is_some() && self.notes.saved != Some(SaveReport::Recreated) {
            self.notes.saved = saved;
        }
        Ok(found)
    }

    /// Merges what another program has written into the working copy.
    ///
    /// From then on it counts as the known file, so that the merged one can take
    /// its place. No save that began earlier must do so: it lacks what was
    /// merged. Only if the foreign file has everything, it stays. What a target may
    /// lack counts here as well: there is no other file that has it.
    fn take_in(&mut self, file: Vec<u8>) -> Result<()> {
        let checksum = Checksum::of(&file);
        let version = self.read_version(&file, self.control())?;
        drop(file);
        let is_old_format = version.is_old_format;
        if is_old_format && !self.file.look(|file| file.journal().may_convert()) {
            return Err(Error::OldFormat);
        }
        let adopted = self.merge(version, true)?;
        let Revision(merged) = adopted.revision;
        let is_behind = adopted.is_target_incomplete;
        let has_file = merged.saturating_sub(u64::from(is_behind));
        self.notes.summary.add(&adopted);
        self.file.settle(|file, written| {
            // Otherwise a save has put the changes of the user beside it, and the
            // next look finds out.
            let accepted = Accepted {
                content: checksum,
                is_old_format,
                is_behind,
            };
            if file.accept(&self.path, accepted) {
                *written = has_file.max(*written);
            }
        });
        Ok(())
    }

    fn read_version(
        &self,
        file: &[u8],
        control: &dyn crypto::Control,
    ) -> keemesh_core::Result<Version> {
        Version::open(file, &self.keys, &self.confirmed, control)
    }

    /// Merges a version into the database. The state counts that the database has
    /// at that moment, also if the user has just changed it.
    ///
    /// With `is_own_file`, the state gets a new number if the version lacks
    /// something, also if the database stays as it is.
    fn merge(&self, version: Version, is_own_file: bool) -> Result<Adopted> {
        for _ in 0..MERGES {
            let state = self.visitor.visit(Session::snapshot)??;
            let merged = version.merge_into(&state.content)?;
            let exchange = move |session: &mut Session| {
                session.take_over_merged(state.revision, merged, is_own_file)
            };
            // What is not needed any more goes away here and not in the thread
            // of the user interface.
            if let Ok((adopted, _old)) = self.visitor.visit(exchange)? {
                return Ok(adopted);
            }
        }
        let merge_there = move |session: &mut Session| {
            let state = session.snapshot()?;
            let merged = version.merge_into(&state.content)?;
            let result = session.take_over_merged(state.revision, merged, is_own_file);
            result.map_err(|_| Error::Changed)
        };
        let (adopted, _old) = self.visitor.visit(merge_there)??;
        Ok(adopted)
    }
}

impl Local for Side<'_> {
    type Version = Version;

    /// Brings the working copy up to date first. What the user has entered or
    /// another program has written is then part of this sync.
    fn working_copy(&mut self) -> std::result::Result<WorkingCopy, WorkingCopyFailed> {
        let saved = self.settle().map_err(|_| WorkingCopyFailed)?;
        Ok(WorkingCopy {
            checksum: Checksum::of(&saved.file),
            is_old_format: saved.is_old_format,
            mark: SaveMark::of(&saved.file),
        })
    }

    fn open(
        &mut self,
        file: Vec<u8>,
        control: &dyn Control,
    ) -> keemesh_core::Result<Opened<Version>> {
        let version = self.read_version(&file, control)?;
        Ok(Opened {
            is_old_format: version.is_old_format,
            latest_change: latest_change(&version.content().database),
            version,
        })
    }

    fn adopt(&mut self, version: Version) -> keemesh_core::Result<Adopted> {
        self.merge(version, false).map_err(|error| match error {
            Error::Core(error) => error,
            // The database was locked or changed without an end.
            _ => keemesh_core::Error::Cancelled,
        })
    }

    fn save(&mut self) -> std::result::Result<Saved, WorkingCopyFailed> {
        self.settle().map_err(|_| WorkingCopyFailed)
    }

    fn about_to_send(&mut self, target: usize, sent: &Sent) -> keemesh_core::Result<()> {
        let Some(&target) = self.targets.get(target) else {
            return Ok(());
        };
        let sent = sent.clone();
        let note = move |session: &mut Session| session.note_sending(target, sent);
        let noted = self.visitor.visit(note);
        noted.map_err(|_| keemesh_core::Error::Cancelled)
    }
}

fn cancelled() -> Error {
    Error::Core(keemesh_core::Error::Cancelled)
}

/// Whether a file is of version 3. Its header says so without a key.
pub(super) fn is_old_format(file: &[u8]) -> Result<bool> {
    let file = LockedFile::read(file, &Limits::DESKTOP)?;
    Ok(file.header().version().major < 4)
}
