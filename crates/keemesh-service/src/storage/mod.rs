//! Writing files so that nothing is lost (DB-07 to DB-09, CFG-05).
//!
//! This is the only module that writes and deletes. A file is never changed in
//! place: a complete new one is written beside it and takes over its name.
//! Whatever happens in between, the name always stands for a complete file. The
//! only exception is a sync target that the user has set up so, see
//! [`shared::overwrite`].
//!
//! # The steps of a save
//!
//! 1. Create a file with a name of its own in the same folder, closed to
//!    everybody else, and write the content.
//! 2. Give it the rights of the file whose place it takes.
//! 3. Force it to the medium, read it back from there and compare it. A
//!    medium that loses data is noticed while the old file still exists.
//! 4. Look whether the file on the medium still has the content that was read
//!    or written last. If another program has changed it, the new file does
//!    not replace it. The caller merges both, see [`crate::foreign`]; if that is
//!    not possible, the new file gets a free name beside it.
//! 5. Rename the new file, which happens at once or not at all.
//! 6. Force the names in the folder to the medium.
//!
//! An error at any step removes the new file and leaves the old one as it is.
//! If the program or the computer ends in the middle, the new file stays
//! behind under its own name, see [`leftovers`].
//!
//! # What another program can still do
//!
//! Between the last look in step 4 and the renaming in step 5 lie two calls
//! of the system. If another program replaces the file exactly there, its
//! version is lost. This program itself does not get in there when it runs
//! twice, see [`keemesh_platform::files::claim`]. The kernel could exchange
//! both files instead, so that nothing is ever overwritten. For programs that
//! watch the folder, such as a sync client, every save would then look as if
//! the database had been moved away. That happens with every save, the other
//! case practically never.
//!
//! A program that opens the file before the renaming and writes into it
//! afterwards writes into a file without a name. No procedure can prevent
//! that.

mod compare;
mod deletion;
mod export;
mod journal;
mod latest;
mod names;
mod reading;
pub(crate) mod shared;
mod single;
mod stored;
mod temporary;
#[cfg(test)]
pub(crate) mod tests;

use std::io;

pub use compare::FileState;
pub(crate) use compare::open_only_file;
pub(crate) use deletion::{Candidate, NotDeleted, delete_for_ever};
pub(crate) use export::export;
pub(crate) use journal::{Journal, Replacement};
pub(crate) use latest::Latest;
pub use names::Leftover;
pub(crate) use names::{MAX_NAME, folder_of, follow_links, leftovers, suggest_free};
pub(crate) use reading::{GRACE, read_settled};
pub(crate) use single::{
    check_folder_of, create_beside, create_new, make_permanent, move_aside, replace_any,
};
pub(crate) use stored::{Accepted, OnMedium, StoredFile, Written};

/// The steps of a save, in their order, and those of a sync target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// The new file is created.
    Create,
    /// A piece of the content is written.
    Write,
    /// The new file gets the rights of the old one.
    Rights,
    /// The new file is forced to the medium.
    Flush,
    /// A piece of the new file is read back.
    ReadBack,
    /// The file on the medium is compared with the one that is known.
    Compare,
    /// The last look at the file on the medium, and the renaming.
    Rename,
    /// The names in the folder are forced to the medium.
    FlushFolder,
    /// A file at a sync target is looked at, or one that another program has
    /// written.
    Look,
    /// A file at a sync target was read to its end.
    Loaded,
    /// A file at a sync target is deleted.
    Delete,
}

/// Is asked before every step of a save; an error is treated like one of the
/// step itself. The program lets every step happen, see [`no_watch`]. The tests
/// use it to let a step fail, to end the program there or to play another
/// program that touches the file at that moment.
pub(crate) type Watch<'a> = &'a dyn Fn(Step) -> io::Result<()>;

/// A [`Watch`] that goes along to another thread.
pub(crate) type StepWatch = dyn Fn(Step) -> io::Result<()> + Send + Sync;

/// Lets every step happen.
#[allow(clippy::unnecessary_wraps)]
pub(crate) fn no_watch(_: Step) -> io::Result<()> {
    Ok(())
}
