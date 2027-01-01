//! Sending the working copy without the master password (SYNC-07).

use super::{
    Job, Report,
    access::{Halt, Step},
    run::{Run, Sendable},
    sending::Basis,
};
use keemesh_core::kdbx::is_cut_off;

use crate::{
    decide::{
        AfterLook, BeforeLook, BeforeWrite, LockedLoad, after_load_while_locked,
        before_look_while_locked, is_unchanged,
    },
    fingerprint::Checksum,
    local::WorkingCopy,
    target::Control,
};

/// The working copy of a locked database.
#[derive(Debug, Clone, Copy)]
pub struct LockedCopy<'f> {
    /// The bytes of the file, as they are on the medium at this moment.
    pub file: &'f [u8],
    /// Whether it is of KDBX 3.1. The header says so without a key.
    pub is_old_format: bool,
}

/// Sends changes that have not arrived yet, as long as nothing has to be merged
/// for that.
///
/// The file goes to the target byte for byte, and only if the target certainly
/// still has the version that is in it. In every other case the status is
/// [`Status::Locked`](crate::status::Status::Locked).
///
/// Returns `None` if nothing is pending. The target was not asked then, so
/// nothing is known about it that was not known before.
pub fn send_while_locked<'t>(
    job: Job<'t>,
    copy: LockedCopy<'_>,
    limit: u64,
    control: &'t dyn Control,
) -> Option<Report> {
    let checksum = Checksum::of(copy.file);
    let status = match before_look_while_locked(&job.known, checksum) {
        BeforeLook::Look => {
            let copy = Sendable {
                file: copy.file,
                checksum,
                is_old_format: copy.is_old_format,
            };
            let mut run = Run::new(job, limit, control);
            while run.is_open() {
                let result = run.try_to_send_locked(copy);
                run.go_on_locked(result, copy);
            }
            return Some(run.report());
        }
        BeforeLook::Nothing => return None,
        BeforeLook::Stop(status) => status,
    };
    Some(Report {
        status,
        known: job.known,
        has_written: false,
        was_unchecked: false,
    })
}

impl Run<'_> {
    fn try_to_send_locked(&mut self, copy: Sendable<'_>) -> Step<()> {
        self.known.keep_sent_for(copy.checksum);
        let seen = match self.look(copy.checksum)? {
            (AfterLook::Load, Some(seen)) => seen,
            (AfterLook::Nothing, _) => return Ok(()),
            (AfterLook::Stop(status), _) => return Err(Halt::Stop(status)),
            (AfterLook::Create | AfterLook::Load, _) => return self.send(None, copy),
        };
        let fingerprint = self.known.fingerprint.as_ref();
        let (checksum, is_rest) = match fingerprint {
            // The attributes are enough.
            Some(known) if is_unchanged(&seen.look, &self.known, seen.at) => {
                (known.checksum, false)
            }
            _ => {
                let file = self.access.load()?;
                // Without the key only a cut tells that the file is not whole.
                let is_rest = is_cut_off(&file) && self.known.has_sent_rest(&file, copy.checksum);
                (Checksum::of(&file), is_rest)
            }
        };
        let known = fingerprint.filter(|known| known.checksum == checksum);
        let is_old_format = known.is_some_and(|known| known.is_old_format);
        let basis = Basis { seen, checksum };
        match after_load_while_locked(checksum, is_rest, &self.known, copy.checksum) {
            LockedLoad::UpToDate => {
                let copy = WorkingCopy {
                    checksum: copy.checksum,
                    is_old_format: copy.is_old_format,
                    // Without the key nobody can tell whether the working copy
                    // itself is as it was. What was noted has to do.
                    mark: None,
                };
                self.note_up_to_date(basis, copy);
                return Ok(());
            }
            LockedLoad::Write => {}
            LockedLoad::Stop(status) => return Err(Halt::Stop(status)),
        }
        match self.may_write(true, is_old_format, copy) {
            BeforeWrite::Stop(status) => Err(Halt::Stop(status)),
            BeforeWrite::Nothing | BeforeWrite::Write => self.send(Some(&basis), copy),
        }
    }
}
