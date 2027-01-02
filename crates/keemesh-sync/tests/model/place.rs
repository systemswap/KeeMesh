//! The places with the files of a family.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use keemesh_sync::target::{Attributes, Moment, Result, TargetError, Version};

/// The name of the database at every place.
pub(crate) const DATABASE: &str = "Family.kdbx";

/// What a place is like.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    /// A network share: a number for each file, exact times, no versions.
    Share,
    /// A WebDAV server without versions.
    Plain,
    /// A WebDAV server with versions that replaces a file as a whole.
    Versions,
    /// The same, but what has arrived of a broken upload stays, and the setup has
    /// found that out.
    Halves,
    /// The same, and it is written in its place nevertheless: a file there has shares
    /// and a history.
    Cloud,
    /// A share that cannot rename files.
    Direct,
    /// A WebDAV server with versions that cannot rename files.
    DirectVersions,
}

pub(crate) const KINDS: [Kind; 7] = [
    Kind::Share,
    Kind::Plain,
    Kind::Versions,
    Kind::Halves,
    Kind::Cloud,
    Kind::Direct,
    Kind::DirectVersions,
];

impl Kind {
    pub(crate) fn has_versions(self) -> bool {
        matches!(
            self,
            Self::Versions | Self::Halves | Self::Cloud | Self::DirectVersions
        )
    }

    pub(crate) fn is_share(self) -> bool {
        matches!(self, Self::Share | Self::Direct)
    }

    pub(crate) fn overwrites_directly(self) -> bool {
        matches!(self, Self::Direct | Self::DirectVersions)
    }

    /// Whether the old file is gone as soon as the new one begins to arrive.
    pub(crate) fn loses_old_file(self) -> bool {
        self != Self::Versions
    }
}

#[derive(Debug, Clone)]
pub(crate) struct File {
    pub(crate) content: Arc<Vec<u8>>,
    modified: i64,
    changed: i64,
    id: u128,
}

/// A change at a place.
#[derive(Debug, Clone)]
pub(crate) enum Change {
    Write {
        name: String,
        content: Arc<Vec<u8>>,
        only_if: OnlyIf,
    },
    Rename {
        from: String,
        to: String,
        replaces: bool,
    },
    Delete {
        name: String,
    },
}

#[derive(Debug, Clone)]
pub(crate) enum OnlyIf {
    Missing,
    Version(String),
    Nothing,
}

/// A change that the sender believes to be lost.
#[derive(Debug, Clone)]
struct Late {
    /// The number of the call before which it happens, or `None`: when somebody says so.
    before: Option<u64>,
    change: Change,
    by: usize,
}

/// The database was another one afterwards.
#[derive(Debug, Clone)]
pub(crate) struct Replacement {
    pub(crate) by: usize,
    /// The file that is gone.
    pub(crate) before: Option<Arc<Vec<u8>>>,
    /// The file that was sent, also if only a part of it has arrived.
    pub(crate) sent: Option<Arc<Vec<u8>>>,
}

/// What one place has, and everything that has happened there.
#[derive(Debug, Clone)]
pub(crate) struct Place {
    pub(crate) kind: Kind,
    pub(crate) files: BTreeMap<String, File>,
    /// The difference of its clock to the real time, in milliseconds.
    pub(crate) offset: i64,
    /// So much larger than it is a file seems to be.
    pub(crate) wrong_size: u64,
    late: Vec<Late>,
    ids: u128,
    pub(crate) replacements: Vec<Replacement>,
    /// The one before the last change of the database, for caches.
    pub(crate) before: Option<File>,
}

impl Place {
    pub(crate) fn new(kind: Kind) -> Self {
        Self {
            kind,
            files: BTreeMap::new(),
            offset: 0,
            wrong_size: 0,
            late: Vec::new(),
            ids: 0,
            replacements: Vec::new(),
            before: None,
        }
    }

    pub(crate) fn database(&self) -> Option<&File> {
        self.files.get(DATABASE)
    }

    fn version_of(file: &File) -> String {
        // As servers do it: from the number of the file, its size and its time.
        let seconds = file.modified.div_euclid(1000);
        format!("\"{:x}-{:x}\"", file.content.len(), seconds)
    }

    /// Carries a change out.
    pub(crate) fn change(&mut self, change: Change, by: usize, now: i64) -> Result<()> {
        let sent = match &change {
            Change::Write { content, .. } => Some(Arc::clone(content)),
            Change::Rename { from, .. } => self.files.get(from).map(|it| Arc::clone(&it.content)),
            Change::Delete { .. } => None,
        };
        self.change_with(change, sent, by, now)
    }

    pub(crate) fn change_with(
        &mut self,
        change: Change,
        sent: Option<Arc<Vec<u8>>>,
        by: usize,
        now: i64,
    ) -> Result<()> {
        let time = now + self.offset;
        let before = self.database().cloned();
        let result = self.carry_out(change, time);
        let is_same = match (&before, self.database()) {
            (None, None) => true,
            (Some(one), Some(other)) => one.content == other.content && one.id == other.id,
            _ => false,
        };
        if !is_same {
            let content = before.as_ref().map(|file| Arc::clone(&file.content));
            // It can still be there with another name.
            let is_kept = |gone: &Arc<Vec<u8>>| self.files.values().any(|it| it.content == *gone);
            self.replacements.push(Replacement {
                by,
                before: content.filter(|gone| !is_kept(gone)),
                sent,
            });
            self.before = before;
        }
        result
    }

    /// The change happens before the call with the number `before`, or at the very end.
    pub(crate) fn change_later(&mut self, before: Option<u64>, change: Change, by: usize) {
        self.late.push(Late { before, change, by });
    }

    fn carry_out(&mut self, change: Change, time: i64) -> Result<()> {
        match change {
            Change::Write {
                name,
                content,
                only_if,
            } => {
                let present = self.files.get(&name);
                match (&only_if, present) {
                    (OnlyIf::Missing, Some(_)) | (OnlyIf::Version(_), None) => {
                        return Err(TargetError::Changed);
                    }
                    (OnlyIf::Version(version), Some(file))
                        if *version != Self::version_of(file) =>
                    {
                        return Err(TargetError::Changed);
                    }
                    _ => {}
                }
                // A direct write keeps the number of the file.
                let id = match present {
                    Some(file) if self.kind.is_share() => file.id,
                    _ => {
                        self.ids += 1;
                        self.ids
                    }
                };
                let file = File {
                    content,
                    modified: time,
                    changed: time,
                    id,
                };
                self.files.insert(name, file);
                Ok(())
            }
            Change::Rename { from, to, replaces } => {
                if !self.files.contains_key(&from) {
                    return Err(TargetError::Missing);
                }
                if !replaces && self.files.contains_key(&to) {
                    return Err(TargetError::Changed);
                }
                let mut file = self.files.remove(&from).unwrap();
                file.changed = time;
                self.files.insert(to, file);
                Ok(())
            }
            Change::Delete { name } => {
                let file = self.files.remove(&name);
                file.map(drop).ok_or(TargetError::Missing)
            }
        }
    }

    pub(crate) fn look(&self, file: &File) -> Attributes {
        let whole = |time: i64| Moment::from_seconds(time.div_euclid(1000));
        let is_share = self.kind.is_share();
        Attributes {
            size: Some(u64::try_from(file.content.len()).unwrap() + self.wrong_size),
            modified: Some(if is_share {
                moment(file.modified)
            } else {
                whole(file.modified)
            }),
            changed: is_share.then(|| moment(file.changed)),
            id: is_share.then_some(file.id),
            version: self.kind.has_versions().then(|| Version {
                value: Self::version_of(file),
                is_weak: false,
            }),
        }
    }
}

/// A time in milliseconds.
pub(crate) fn moment(time: i64) -> Moment {
    let rest = u32::try_from(time.rem_euclid(1000)).unwrap() * 1_000_000;
    Moment::new(time.div_euclid(1000), rest).unwrap()
}

/// All places, and the real time in milliseconds.
#[derive(Debug, Clone)]
pub(crate) struct World {
    pub(crate) now: i64,
    pub(crate) places: Vec<Place>,
    /// The number of calls so far.
    pub(crate) calls: u64,
    pub(crate) trace: Vec<String>,
}

impl World {
    pub(crate) fn new(places: Vec<Place>) -> Arc<Mutex<Self>> {
        Arc::new(Mutex::new(Self {
            now: 1_800_000_000_000,
            places,
            calls: 0,
            trace: Vec::new(),
        }))
    }

    pub(crate) fn let_late_changes_happen(&mut self, all: bool) {
        for number in 0..self.places.len() {
            let late = std::mem::take(&mut self.places[number].late);
            for late in late {
                if all || late.before.is_some_and(|before| before <= self.calls) {
                    let text = short(&late.change);
                    let result = self.places[number].change(late.change, late.by, self.now);
                    self.trace.push(format!("   late: {text}: {result:?}"));
                } else {
                    self.places[number].late.push(late);
                }
            }
        }
    }

    /// Everything that is still on its way arrives.
    pub(crate) fn deliver(&mut self) {
        self.let_late_changes_happen(true);
    }
}

pub(crate) fn short(change: &Change) -> String {
    let name = |name: &str| {
        if name == DATABASE {
            "database"
        } else {
            "beside"
        }
        .to_owned()
    };
    match change {
        Change::Write {
            name: to, content, ..
        } => format!("write {} ({} bytes)", name(to), content.len()),
        Change::Rename { from, to, .. } => format!("rename {} to {}", name(from), name(to)),
        Change::Delete { name: what } => format!("delete {}", name(what)),
    }
}

pub(crate) fn content_of(change: &Change) -> Option<Arc<Vec<u8>>> {
    match change {
        Change::Write { content, .. } => Some(Arc::clone(content)),
        _ => None,
    }
}
