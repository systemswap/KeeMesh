//! Folders at targets, with the clock of their file system.

use std::{collections::BTreeMap, sync::Arc};

use keemesh_sync::target::{Moment, TargetError};

/// The name of the database at every target.
pub(crate) const DATABASE: &str = "Family.kdbx";

/// How long after a change a server marks its version as weak.
const WEAK_FOR: i64 = 1000;

/// A file with the times that its file system has given it, in milliseconds.
#[derive(Debug, Clone)]
pub(crate) struct File {
    pub(crate) content: Arc<Vec<u8>>,
    pub(crate) modified: i64,
    pub(crate) changed: i64,
    pub(crate) id: u64,
    /// The step since when it has its name.
    pub(crate) since: u64,
}

/// A version of the database that is not there any more.
#[derive(Debug, Clone)]
pub(crate) struct Past {
    pub(crate) file: File,
    /// The step in which it was replaced or removed.
    pub(crate) until: u64,
}

#[derive(Debug, Clone)]
pub(crate) enum Condition {
    IfMissing,
    IfVersion(String),
    Overwrite,
}

/// A request that changes something.
#[derive(Debug, Clone)]
pub(crate) enum Request {
    Write {
        name: String,
        content: Arc<Vec<u8>>,
        condition: Condition,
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

/// Who has sent a request, and what they knew.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sender {
    pub(crate) device: usize,
    /// The number of its way to the target.
    pub(crate) way: usize,
    /// The step in which they certainly knew the version of the database the last
    /// time.
    pub(crate) last_look: u64,
    /// The step in which the new file was written beside the old one.
    pub(crate) written_beside: u64,
    /// The step in which the request was sent.
    pub(crate) sent: u64,
}

pub(crate) struct Late {
    /// The time at which the request takes effect.
    pub(crate) due: i64,
    pub(crate) request: Request,
    pub(crate) sender: Sender,
}

#[derive(Default)]
pub(crate) struct Server {
    /// The step in which each device has begun to write the last time, for each
    /// of its ways to this target.
    pub(crate) attempts: BTreeMap<(usize, usize), u64>,
    pub(crate) files: BTreeMap<String, File>,
    pub(crate) past: Vec<Past>,
    pub(crate) late: Vec<Late>,
    /// A step of the clock of the file system in milliseconds.
    pub(crate) tick: i64,
    /// The difference of its clock to the real time in milliseconds.
    pub(crate) offset: i64,
    /// Whether everybody writes with a condition that is checked here, nothing
    /// is ever half written, and nobody is told anything wrong. Then no version
    /// is ever lost.
    pub(crate) is_strict: bool,
    /// How often the database got a new content.
    pub(crate) writes: u64,
    /// How often the database was loaded.
    pub(crate) loads: u64,
    pub(crate) last_id: u64,
}

impl Server {
    pub(crate) fn clock(&self, now: i64) -> i64 {
        now + self.offset
    }

    fn file_time(&self, now: i64) -> i64 {
        let clock = self.clock(now);
        clock - clock.rem_euclid(self.tick)
    }

    pub(crate) fn database(&self) -> Option<&File> {
        self.files.get(DATABASE)
    }

    /// The version as servers often make it: from size and time. The quotation
    /// marks belong to it.
    pub(crate) fn version(file: &File) -> String {
        format!("\"{:x}-{:x}\"", file.content.len(), file.modified)
    }

    pub(crate) fn is_weak(&self, file: &File, now: i64) -> bool {
        self.clock(now) - file.modified < WEAK_FOR
    }

    /// Carries out a request. Returns the version of the database that is gone
    /// because of it.
    pub(crate) fn carry_out(
        &mut self,
        request: Request,
        now: i64,
        step: u64,
    ) -> Result<Option<File>, TargetError> {
        let time = self.file_time(now);
        match request {
            Request::Write {
                name,
                content,
                condition,
            } => {
                let old = self.files.get(&name);
                let holds = match condition {
                    Condition::IfMissing => old.is_none(),
                    Condition::IfVersion(version) => old.is_some_and(|old| {
                        Self::version(old) == version && !self.is_weak(old, now)
                    }),
                    Condition::Overwrite => true,
                };
                if !holds {
                    return Err(TargetError::Changed);
                }
                // Who writes into a file keeps its number.
                let id = old.map_or_else(
                    || {
                        self.last_id += 1;
                        self.last_id
                    },
                    |old| old.id,
                );
                let new = File {
                    content,
                    modified: time,
                    changed: time,
                    id,
                    since: step,
                };
                Ok(self.put(name, new, step))
            }
            Request::Rename { from, to, replaces } => {
                if !self.files.contains_key(&from) {
                    return Err(TargetError::Missing);
                }
                if self.files.contains_key(&to) && !replaces {
                    return Err(TargetError::Changed);
                }
                let file = self.files.remove(&from).unwrap();
                if from == DATABASE {
                    self.past.push(Past {
                        file: file.clone(),
                        until: step,
                    });
                }
                let new = File {
                    changed: time,
                    since: step,
                    ..file
                };
                Ok(self.put(to, new, step))
            }
            Request::Delete { name } => {
                let old = self.files.remove(&name).ok_or(TargetError::Missing)?;
                if name != DATABASE {
                    return Ok(None);
                }
                self.past.push(Past {
                    file: old.clone(),
                    until: step,
                });
                Ok(Some(old))
            }
        }
    }

    fn put(&mut self, name: String, new: File, step: u64) -> Option<File> {
        let is_database = name == DATABASE;
        let old = self.files.insert(name, new);
        if !is_database {
            return None;
        }
        self.writes += 1;
        if let Some(old) = &old {
            self.past.push(Past {
                file: old.clone(),
                until: step,
            });
        }
        old
    }

    /// Every version of the database that was here at some time since a step.
    pub(crate) fn versions_since(&self, step: u64) -> impl Iterator<Item = &File> {
        let past = self.past.iter().filter(move |past| past.until >= step);
        past.map(|past| &past.file).chain(self.database())
    }
}

/// A time in milliseconds.
pub(crate) fn moment(milliseconds: i64) -> Moment {
    let rest = u32::try_from(milliseconds.rem_euclid(1000)).unwrap();
    Moment::new(milliseconds.div_euclid(1000), rest * 1_000_000).unwrap()
}
