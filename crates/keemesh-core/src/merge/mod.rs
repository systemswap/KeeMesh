//! Merging two versions of the same database (SYNC-15 to SYNC-25a).
//!
//! Two devices change copies of one database without knowing of each other.
//! [`merge`] makes one database of both and loses nothing that a user has
//! entered: in doubt a thing stays, and it is always the older version that
//! goes into the history.
//!
//! [`merge`] uses nothing but the two databases, no clock and no random
//! numbers. Merging the result again with one of them changes nothing, and
//! devices that merge with the same target come to rest: each one has everything
//! that is there, and nothing that the target needs. Without that, they would
//! upload new files for ever (SYNC-23).
//!
//! # Ties
//!
//! If both sides have changed something in the same second, or if there is no time
//! for it, nothing says which one is newer. Then the remote side counts, which is
//! the file at the target. It is the same one for all devices, so they come together
//! there, and nobody has to write it for that. A device with another program that
//! always keeps its own state in this case comes to rest as well. What a file can lack
//! although nobody has taken it away, as the tags of a group or the name of an icon,
//! still comes from the local side if the target has none, see `fuller`. [`Log`] names
//! the value of the local side that is gone. Only of an entry both versions are kept,
//! and which one is the current one is decided by the contents.
//!
//! # The rules
//!
//! * **Entries** (SYNC-16): the version with the later modification time is the
//!   current one, and the other one goes into the history. With the same time
//!   the greater [`checksum`] decides (SYNC-16a), so both devices choose the
//!   same one. The histories of both sides are united, see `histories`.
//! * **Groups** (SYNC-16): the later properties count. A group has no history: the
//!   older name and the older notes are gone, as in the original.
//! * **Places** (SYNC-17): an object goes where the later move has put it,
//!   whichever version is the current one. Moves that exclude each other are
//!   solved in `tree`, on every device in the same way.
//! * **Deleted objects** (SYNC-18): an object is gone if its record is later
//!   than its last change and its last move. If it was changed or moved after
//!   that, it stays and the record goes (SYNC-18a). Such a group keeps everything
//!   that was deleted together with it. An object that was deleted alone, from a
//!   group that is still there, stays deleted.
//! * **Custom icons** (SYNC-19): the later one of two with the same identifier.
//!   An icon whose deletion the other device does not know yet is gone if no
//!   version refers to it that was changed after the deletion (SYNC-19a).
//! * **Settings** (SYNC-20): each one with the time that the format has for it. The
//!   limits for the histories never become smaller because of the other side, see
//!   `limits`.
//! * **Unknown content**: inside an object it belongs to that object. Of the
//!   database it is united, element by element (KDBX-05).
//!
//! The settings of the file are another matter, see [`merge_settings`].
//!
//! # What can come back
//!
//! The format has records for deleted groups, entries and icons only. Whatever
//! else was removed on one side looks as if the other side had added it. So a
//! version that somebody has removed from a history comes back once, and so
//! does an item of the custom data. That is the safe side of not knowing.
//!
//! # What is checked
//!
//! The result goes through a proof that knows nothing of the rules, see
//! `proof`. [`Log`] says what the merge had to decide (SYNC-21), and [`Changes`]
//! what is different for each side.

mod assemble;
mod checksum;
mod compare;
mod deletions;
mod encoding;
mod fuller;
mod histories;
mod icon_references;
mod icons;
mod limits;
mod lists;
mod log;
mod meta;
mod objects;
mod proof;
mod records;
mod repair;
mod same_version;
mod settings;
mod side;
mod target;
mod tree;
mod unknown;
mod versions;

pub use checksum::{Checksum, checksum};
pub use log::{
    Change, ChangedOnBothSides, Changes, Conflict, DiscardedMove, Log, ObjectChange, ObjectKind,
    Setting, Subject,
};
pub use repair::{Repaired, repair};
pub use settings::{FileSettings, MergedSettings, merge_settings};
pub use side::Side;

use self::{
    assemble::assemble,
    encoding::Digester,
    icons::Icons,
    limits::Limits,
    meta::Settings,
    objects::{Rules, merge_objects},
    proof::proven,
    records::unite_records,
    side::{Both, Index, check_kinds},
    unknown::unite,
};
use crate::{
    edit::check_elements_of,
    error::{Error, Result},
    memory::add,
    model::{Database, Uuid},
};

/// Two versions of a database as one. [`merge`] gives it only after a proof
/// that nothing is lost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Merged {
    /// The merged database.
    pub database: Database,
    /// What it changes on the local side. If nothing, the local version can
    /// stay as it is.
    pub local: Changes,
    /// What it changes on the other side. If nothing, the file there does not
    /// have to be written (SYNC-22).
    ///
    /// Some of what a file can lack is no reason to write it and is not in here:
    /// what another program leaves out again with every save. See
    /// [`Merged::is_remote_complete`].
    pub remote: Changes,
    /// Whether the other side has everything that the merged database has.
    ///
    /// If not, the merged database must be kept somewhere else, even if `remote` is
    /// empty. That matters to whoever merges a file into the open database because
    /// another program has written it in the place of the own one (DB-09): this file
    /// is the only place for what it lacks.
    pub is_remote_complete: bool,
    /// What the merge had to decide.
    pub log: Log,
}

/// Why two versions cannot be merged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum MergeProblem {
    /// The topmost groups are not the same, so these are two databases and not
    /// two versions of one (SYNC-15).
    DifferentDatabases,
    /// Two objects of one side have the same identifier.
    RepeatedIdentifier,
    /// An identifier belongs to a group on one side and to an entry or an icon
    /// on the other one.
    MixedKinds,
    /// The result lacks something that must be in it. This is a mistake of this
    /// program and not of the files. The merge has no result then, and both
    /// versions stay as they are (SYNC-25a).
    NotProven,
}

impl MergeProblem {
    /// See [`Error::code`].
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::DifferentDatabases => "merge-different-databases",
            Self::RepeatedIdentifier => "merge-repeated-identifier",
            Self::MixedKinds => "merge-mixed-kinds",
            Self::NotProven => "merge-not-proven",
        }
    }
}

/// Merges two versions of a database.
///
/// Both stay as they are (SYNC-25a). Which one is the local one makes a difference
/// for the state of the view, which stays the local one, and for what both have
/// changed in the same second: there the remote side counts.
///
/// The identifiers in each of them must be unique. [`repair`] makes them unique.
///
/// # Errors
///
/// * [`MergeProblem`] if the versions do not belong together, if an identifier is
///   not unique on one side, or if it belongs to objects of different kinds on the
///   two sides, which nothing can repair. The result is checked before it is given
///   back; [`MergeProblem::NotProven`] if anything is missing in it,
/// * [`Error::LimitExceeded`] if unknown content would be nested more deeply
///   than a file can hold, because an object goes into a deeper group,
/// * [`Error::OutOfMemory`].
pub fn merge(local: &Database, remote: &Database) -> Result<Merged> {
    if local.root.uuid != remote.root.uuid {
        return Err(Error::Merge(MergeProblem::DifferentDatabases));
    }
    let given = Both { local, remote }.try_map(Index::new)?;
    check_kinds(&given)?;
    let mut digester = Digester::default();
    let digester = &mut digester;
    let mut log = Log::default();

    let database = unite_databases(&given, digester, &mut log)?;
    proven(&given, database, log, digester)
}

fn unite_databases(
    sides: &Both<Index<'_>>,
    digester: &mut Digester,
    log: &mut Log,
) -> Result<Database> {
    let databases = sides.as_ref().map(|side| side.database);
    let meta = databases.map(|database| &database.meta);
    let settings = Settings::of(&meta);
    let limits = Limits::of(&meta, settings.newer());
    let icons = Icons::judge(sides)?;
    let mut rules = Rules {
        limits: &limits,
        icons: &icons.disputed,
        digester,
        log,
    };
    let mut objects = merge_objects(sides, &mut rules)?;
    for icon in icons.kept() {
        add(&mut objects.kept, icon)?;
    }

    let newer = settings.newer();
    let deleted_objects = unite_records(sides, &objects.kept, newer, digester)?;
    let has_group = |uuid: &Uuid| objects.groups.contains_key(uuid);
    let mut meta = settings.unite(&meta, &limits, has_group, digester, &mut log.conflicts)?;
    meta.custom_icons = icons.unite(sides, newer, digester, &mut log.conflicts)?;
    let root = assemble(sides, objects)?;
    check_elements_of(&root)?;
    let root_unknown = databases.map(|database| &database.root_unknown);
    let unknown = databases.map(|database| &database.unknown);
    Ok(Database {
        meta,
        root,
        deleted_objects,
        root_unknown: unite(&root_unknown, newer, digester)?,
        unknown: unite(&unknown, newer, digester)?,
    })
}
