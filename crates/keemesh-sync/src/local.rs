//! What the procedure needs of the open database and its file.
//!
//! The application logic implements this. It has the session, the keys and the
//! only module that writes files; the procedure has none of them.

use keemesh_core::merge::{Changes, Log};

use crate::{
    fingerprint::{Checksum, SaveMark, Sent},
    target::{Control, Moment},
};

/// The working copy cannot be read or written.
///
/// The other side knows why and tells the user itself, as for every other save.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkingCopyFailed;

/// The working copy as it is on the medium.
#[derive(Debug, Clone, Copy)]
pub struct WorkingCopy {
    /// The checksum of the file.
    pub checksum: Checksum,
    /// Whether it is of KDBX 3.1.
    pub is_old_format: bool,
    /// What tells it from every other save, also if only a part of it has arrived
    /// at a target. The program can have ended before it noted that it was sent.
    pub mark: Option<SaveMark>,
}

/// Counts the states of the open database: two states with the same number are
/// the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Revision(pub u64);

/// A file that was loaded from a target and opened.
#[derive(Debug)]
pub struct Opened<V> {
    /// What [`Local::adopt`] needs.
    pub version: V,
    /// Whether the file is of KDBX 3.1 (KDBX-02a).
    pub is_old_format: bool,
    /// The latest time at which anything in it was changed, moved or deleted.
    /// The times at which entries expire do not count.
    pub latest_change: Option<Moment>,
}

/// What [`Local::adopt`] did.
#[derive(Debug)]
pub struct Adopted {
    /// What is different in the database now.
    pub changes: Changes,
    /// What the merge had to decide.
    pub log: Log,
    /// Whether the database has something now that the file does not have
    /// (SYNC-22), or whether the file must be written for another reason: other
    /// settings (SYNC-20a) or an older master key (PW-11).
    pub is_target_behind: bool,
    /// Whether the file lacks anything at all. Another program leaves some of it
    /// out again with every save, so that alone is no reason to write the file each
    /// time. But every working copy has to arrive once with everything in it.
    pub is_target_incomplete: bool,
    /// The state of the database directly after the merge.
    pub revision: Revision,
}

/// The working copy after [`Local::save`].
#[derive(Debug)]
pub struct Saved {
    /// The bytes of the file on the medium. They are sent as they are
    /// (SYNC-26a).
    pub file: Vec<u8>,
    /// Whether they are of KDBX 3.1.
    pub is_old_format: bool,
    /// The state of the database that is in the file.
    pub revision: Revision,
}

/// The open database and its working copy.
///
/// The user can go on working while a sync runs. Only [`Local::adopt`] and the
/// start of [`Local::save`] need the database for themselves for a moment
/// (SYNC-25).
pub trait Local {
    /// A version of the database that was opened and not merged yet.
    type Version;

    /// The working copy as it is on the medium at this moment.
    ///
    /// It has to be read for that. A value that is remembered would hide what
    /// another program has done. If it is not the one that this program has written
    /// last, the next [`Local::save`] merges it.
    ///
    /// # Errors
    ///
    /// [`WorkingCopyFailed`].
    fn working_copy(&mut self) -> Result<WorkingCopy, WorkingCopyFailed>;

    /// Opens a file from a target. It changes nothing.
    ///
    /// Identifiers that are not unique are repaired here, see
    /// [`keemesh_core::merge::repair`].
    ///
    /// # Errors
    ///
    /// Those of the core. The difference between them decides about the target:
    /// a wrong key leads to a question, and a damaged file is never overwritten.
    fn open(
        &mut self,
        file: Vec<u8>,
        control: &dyn Control,
    ) -> keemesh_core::Result<Opened<Self::Version>>;

    /// Merges a version into the database, in the state that this has now and not
    /// in the one from the start of the sync.
    ///
    /// The number of the state changes only if the content does.
    ///
    /// # Errors
    ///
    /// Those of [`keemesh_core::merge::merge`]. The database is as before then
    /// (SYNC-25a).
    fn adopt(&mut self, version: Self::Version) -> keemesh_core::Result<Adopted>;

    /// Makes sure that the working copy on the medium has everything that is in
    /// the database, and gives its bytes.
    ///
    /// * If it has everything already, it must stay as it is, byte for byte.
    ///   Every save gives other bytes for the same content (SYNC-12), and all
    ///   devices would send new files to each other for ever.
    /// * If another program has changed the file in the meantime, both states are
    ///   merged first (DB-09).
    /// * The result has everything that was in the file of the last call of
    ///   [`Local::working_copy`] or of this function. The procedure relies on that: it
    ///   replaces a target without a merge if the working copy includes what is there
    ///   (SYNC-07). A whole backup must not take the place of the database while a sync
    ///   runs.
    ///
    /// # Errors
    ///
    /// [`WorkingCopyFailed`]. Nothing is sent then.
    fn save(&mut self) -> Result<Saved, WorkingCopyFailed>;

    /// Remembers what is about to be sent to a target, as [`Known::sent`] of it.
    /// `target` is the number of its job.
    ///
    /// If nobody remembers it, a sync that does not come to its end leaves a part of
    /// a file at some servers, and the next one cannot tell that it is from here
    /// (SYNC-26). The report at the end comes too late for that: the user can lock the
    /// database meanwhile, and the program can end.
    ///
    /// # Errors
    ///
    /// [`keemesh_core::Error::Cancelled`] if nobody is there any more. Nothing is sent
    /// then.
    ///
    /// [`Known::sent`]: crate::fingerprint::Known::sent
    fn about_to_send(&mut self, target: usize, sent: &Sent) -> keemesh_core::Result<()> {
        let _ = (target, sent);
        Ok(())
    }
}
