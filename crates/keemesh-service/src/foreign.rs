//! What another program has written into the file of an open database (DB-09).
//!
//! It is merged like the file of another device and never overwritten. The order
//! keeps both sides safe:
//!
//! 1. A job reads the file, opens it and merges it with the state that it was to
//!    save. Nothing is written yet.
//! 2. The session takes the result into memory, see [`crate::Session::saved`]. If
//!    the user has changed something meanwhile, it merges with that state.
//! 3. Only now the file counts as the known one, and the next save may take its
//!    place. Every save that began earlier lacks something, and its number says
//!    so: it is left out.
//!
//! Whatever happens in between, the file has what the other program has written,
//! and the memory has the rest. If the other program writes once more, the next
//! save finds another file again and begins anew.

use std::{io, sync::Arc, thread};

use keemesh_core::{
    Error as CoreError,
    crypto::{Control, Progress},
    kdbx::{Confirmed, Limits},
    merge,
};
use keemesh_platform::files::is_in_use;
use keemesh_sync::fingerprint::Checksum;

use crate::{
    error::{Error, Result},
    jobs::Content,
    keys::KeyRing,
    storage::{Accepted, GRACE, Latest, OnMedium, Step, StoredFile, Watch},
    sync::{MergeResult, merge_contents},
};

/// How often a file that is damaged is read again. The other program may still be
/// writing it.
const ROUNDS: u32 = 5;

/// Another state of the database, opened and in order.
#[derive(Debug)]
pub(crate) struct Version {
    content: Content,
    /// Whether its file has two objects with the same identifier.
    is_repaired: bool,
    /// Whether its file is of version 3.
    pub(crate) is_old_format: bool,
}

impl Version {
    /// Opens a file with the master key of the session.
    ///
    /// # Errors
    ///
    /// Those of [`KeyRing::open`] and [`merge::repair`].
    pub(crate) fn open(
        file: &[u8],
        keys: &KeyRing,
        confirmed: &Confirmed,
        control: &dyn Control,
    ) -> keemesh_core::Result<Self> {
        let opened = keys.open(file, confirmed, control)?;
        let mut database = opened.content.database;
        let is_repaired = !merge::repair(&mut database)?.is_empty();
        Ok(Self {
            content: Content {
                database: Arc::new(database),
                settings: Arc::new(opened.content.settings),
                key: opened.key,
                master_key: opened.master_key,
            },
            is_repaired,
            is_old_format: opened.version.major < 4,
        })
    }

    /// The content of the file.
    pub(crate) fn content(&self) -> &Content {
        &self.content
    }

    /// Merges this version into the one that is open. Neither of them is changed.
    ///
    /// # Errors
    ///
    /// Those of [`merge_contents`].
    pub(crate) fn merge_into(&self, own: &Content) -> keemesh_core::Result<MergeResult> {
        let mut merged = merge_contents(own, &self.content)?;
        if self.is_repaired {
            // The file still has two objects with one identifier.
            merged.needs_file();
        }
        Ok(merged)
    }
}

/// A state of the open file that another program has written, ready to be taken
/// over.
#[derive(Debug)]
pub(crate) struct Foreign {
    pub(crate) version: Version,
    /// What comes out with the state of the job that has found it.
    pub(crate) merged: MergeResult,
    pub(crate) exchange: Exchange,
}

/// The file as it was known when another one was found in its place, and that one.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Exchange {
    known: Checksum,
    found: Checksum,
    /// Whether the one that was found is of version 3.
    is_old_format: bool,
}

impl Exchange {
    /// Takes the file of the other program for the known one, so that the next save
    /// replaces it. Everything that is in it has to be in memory already. `number`
    /// is that of the newest state that the file does not need any more, and `is_behind`
    /// says whether the file lacks something of it or of the state that follows.
    ///
    /// Returns `false` and changes nothing if it is not known whether that is still
    /// the file: a save is going on, or there was one since. The next save finds
    /// out. This never waits.
    pub(crate) fn accept(self, file: &Latest<StoredFile>, number: u64, is_behind: bool) -> bool {
        let accepted = file.settle_now(|file, written| {
            let is_next = file.content() == self.known;
            if is_next {
                let path = file.path().to_owned();
                let accepted = Accepted {
                    content: self.found,
                    is_old_format: self.is_old_format,
                    is_behind,
                };
                file.accept(&path, accepted);
                *written = number.max(*written);
            }
            is_next
        });
        accepted == Some(true)
    }
}

/// What a look at the file has brought.
#[derive(Debug)]
pub(crate) enum Look {
    /// Another program has written this state of the database.
    Foreign(Box<Foreign>),
    /// The file is the known one, or it is gone.
    Nothing,
    /// There is something with which this database cannot be merged: it cannot be
    /// read, it has another key, or it is another database.
    Unusable,
}

/// Cancels the work for somebody who has discarded the changes.
struct WhileWanted<'a>(&'a Latest<StoredFile>);

impl Control for WhileWanted<'_> {
    fn is_cancelled(&self) -> bool {
        self.0.is_given_up()
    }

    fn progress(&self, _: Progress) {}
}

/// Reads what is on the medium and merges it with `own`, if it comes from another
/// program. The keys are those of the session, and `confirmed` are the costs to
/// which the user has agreed for its file.
///
/// A file that is damaged is read again after a while: some programs write into the
/// file itself, and a half of it looks like a damaged one.
///
/// # Errors
///
/// * [`Error::Discarded`] if nobody wants the changes any more,
/// * [`keemesh_core::Error::OutOfMemory`], and [`Error::Read`] if another program
///   does not let anybody read the file at the moment. It can be merged later.
/// * the error of `watch`.
pub(crate) fn look(
    file: &Latest<StoredFile>,
    own: &Content,
    keys: &KeyRing,
    confirmed: &Confirmed,
    watch: Watch<'_>,
) -> Result<Look> {
    for round in 1..=ROUNDS {
        watch(Step::Look).map_err(|error| Error::write(&error))?;
        let limit = Limits::DESKTOP.file_size;
        let (on_medium, known) = file.look(|file| (file.on_medium(limit), file.content()));
        let data = match on_medium {
            Ok(OnMedium::Foreign(data)) => data,
            Ok(OnMedium::Known(_) | OnMedium::Missing) => return Ok(Look::Nothing),
            Err(error) if error.kind() == io::ErrorKind::OutOfMemory => {
                return Err(CoreError::OutOfMemory.into());
            }
            Err(error) if is_in_use(&error) => return Err(Error::read(&error)),
            Err(_) => return Ok(Look::Unusable),
        };
        let found = Checksum::of(&data);
        let opened = Version::open(&data, keys, confirmed, &WhileWanted(file));
        drop(data);
        let merged = opened.and_then(|version| {
            let merged = version.merge_into(own)?;
            Ok((version, merged))
        });
        match merged {
            Ok((version, merged)) => {
                let exchange = Exchange {
                    known,
                    found,
                    is_old_format: version.is_old_format,
                };
                return Ok(Look::Foreign(Box::new(Foreign {
                    version,
                    merged,
                    exchange,
                })));
            }
            Err(CoreError::Cancelled) => return Err(Error::Discarded),
            Err(error @ CoreError::OutOfMemory) => return Err(error.into()),
            Err(CoreError::Damaged(_) | CoreError::NotKdbx) if round < ROUNDS => {
                thread::sleep(GRACE);
            }
            Err(_) => break,
        }
    }
    Ok(Look::Unusable)
}
