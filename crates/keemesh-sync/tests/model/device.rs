//! A device of the family: the program with its open database, the working copy, and
//! what is remembered of the places.

use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
};

use keemesh_core::{
    edit,
    kdbx::Attachment,
    merge::{FileSettings, merge, merge_settings},
    model::{EntryVersion, Time, Uuid},
    secret::SecretBytes,
};
use keemesh_sync::{
    decide::Agreed,
    fingerprint::{Checksum, Known, SaveMark},
    local::{Adopted, Local, Opened, Revision, Saved, WorkingCopy, WorkingCopyFailed},
    procedure::{Job, LockedCopy, send_while_locked, sync},
    status::Status,
    target::{Control, Moment, Target},
};

use crate::{
    book::{Book, Content, Fact, facts},
    faults::{Fault, TargetErrorKind, Then, Wrong},
    place::World,
    way::{Before, Course, Watch, Way},
};

/// The consent of a user to everything.
pub(crate) const EVERYTHING: Agreed = Agreed {
    create_again: true,
    replace_unreadable: true,
    other_clock: true,
    conversion: true,
};

/// He was not asked.
pub(crate) const NOTHING: Agreed = Agreed {
    create_again: false,
    replace_unreadable: false,
    other_clock: false,
    conversion: false,
};

/// One device.
pub(crate) struct Device {
    pub(crate) number: usize,
    pub(crate) world: Arc<Mutex<World>>,
    /// The places with which it syncs.
    pub(crate) places: Vec<usize>,
    /// The difference of its clock to the real time, in milliseconds.
    pub(crate) offset: i64,
    pub(crate) memory: Content,
    revision: u64,
    saved: u64,
    /// The working copy.
    pub(crate) disk: Vec<u8>,
    /// The working copy that the program has read or written last.
    seen: Checksum,
    /// The configuration on the medium.
    pub(crate) known: Vec<Known>,
    /// Which file the working copy has replaced since the program has started.
    journal: Vec<(Checksum, Checksum)>,
    pub(crate) before_call: Option<Before>,
    course: Arc<Mutex<Course>>,
    /// What only this device has: entered and saved.
    pub(crate) entered: Book,
}

/// How a sync has ended.
#[derive(Debug, Clone)]
pub(crate) struct End {
    /// `None` if the result does not count any more.
    pub(crate) status: Option<Vec<Status>>,
    /// Whether the fault has happened at all.
    pub(crate) has_failed: bool,
    /// Whether another fault in the same call is exactly the same.
    pub(crate) is_double: bool,
}

impl Device {
    /// A device with a copy of this file as its working copy.
    pub(crate) fn new(
        number: usize,
        world: &Arc<Mutex<World>>,
        places: Vec<usize>,
        file: &[u8],
    ) -> Self {
        Self {
            number,
            world: Arc::clone(world),
            known: vec![Known::default(); places.len()],
            places,
            offset: 0,
            memory: Content::from_file(file).unwrap(),
            revision: 0,
            saved: 0,
            disk: file.to_vec(),
            seen: Checksum::of(file),
            journal: Vec::new(),
            before_call: None,
            course: Arc::default(),
            entered: Book::default(),
        }
    }

    pub(crate) fn now(&self) -> Time {
        let now = self.world.lock().unwrap().now + self.offset;
        Time::from_unix(now.div_euclid(1000)).unwrap()
    }

    /// The same device in another world.
    pub(crate) fn copy_to(&self, world: &Arc<Mutex<World>>) -> Self {
        Self {
            number: self.number,
            world: Arc::clone(world),
            places: self.places.clone(),
            offset: self.offset,
            memory: self.memory.clone(),
            revision: self.revision,
            saved: self.saved,
            disk: self.disk.clone(),
            seen: self.seen,
            known: self.known.clone(),
            journal: self.journal.clone(),
            before_call: None,
            course: Arc::default(),
            entered: self.entered.clone(),
        }
    }

    fn note(&self, text: &str) {
        let line = format!("device {} {text}", self.number);
        self.world.lock().unwrap().trace.push(line);
    }

    /// The user changes the database and saves it.
    pub(crate) fn edit(&mut self, change: impl FnOnce(&mut Content, Time)) {
        self.edit_if(|content, now| {
            change(content, now);
            true
        });
    }

    /// As [`Self::edit`], but the change says whether it was possible.
    pub(crate) fn edit_if(&mut self, change: impl FnOnce(&mut Content, Time) -> bool) {
        let now = self.now();
        if change(&mut self.memory, now) {
            self.revision += 1;
            self.save().unwrap();
        }
    }

    /// A new entry with this text, or a new password if the entry is there.
    pub(crate) fn enter(&mut self, entry: Uuid, text: &str) {
        self.note(&format!("enters {text:?}"));
        let text = text.to_owned();
        self.edit(|content, now| {
            let database = &mut content.database;
            if let Some(present) = database.entry(entry) {
                let mut version = present.current.clone();
                version.set_field("Password", text.clone().into(), true);
                assert!(edit::change_entry(database, entry, version, now).unwrap());
            } else {
                let mut version = EntryVersion::with_uuid(entry);
                version.set_field("Title", text.clone().into(), false);
                let note = format!("attached to {text}").into_bytes();
                version.set_attachment("note.txt", Attachment::new(SecretBytes::from(note), false));
                let root = database.root.uuid;
                edit::add_entry(database, root, version, now).unwrap();
            }
        });
        let facts = facts(&self.memory.database);
        let text = format!("={text}");
        let mine = |fact: &Fact| fact.entry == entry && fact.text.ends_with(&text);
        let mine: Vec<_> = facts.into_iter().filter(mine).collect();
        assert!(!mine.is_empty());
        self.entered.note(mine);
    }

    /// Brings the working copy up to date, as the program does it.
    fn save(&mut self) -> Result<(), WorkingCopyFailed> {
        if self.course.lock().unwrap().is_over {
            return Err(WorkingCopyFailed);
        }
        let before = Checksum::of(&self.disk);
        if before != self.seen {
            let other = Content::from_file(&self.disk).map_err(|_| WorkingCopyFailed)?;
            self.merge(&other).map_err(|_| WorkingCopyFailed)?;
            self.revision += 1;
        }
        if self.revision == self.saved {
            return Ok(());
        }
        self.disk = self.memory.to_file();
        self.seen = Checksum::of(&self.disk);
        self.saved = self.revision;
        self.journal.push((before, self.seen));
        self.note_saves();
        Ok(())
    }

    fn note_saves(&mut self) {
        for known in &mut self.known {
            for (before, after) in &self.journal {
                known.note_save(*before, *after);
            }
        }
    }

    fn merge(&mut self, other: &Content) -> keemesh_core::Result<Adopted> {
        let settings = merge_settings(
            FileSettings {
                settings: &self.memory.settings,
                meta: &self.memory.database.meta,
            },
            FileSettings {
                settings: &other.settings,
                meta: &other.database.meta,
            },
        )?;
        let merged = merge(&self.memory.database, &other.database)?;
        if !merged.local.is_empty() || settings.is_local_changed {
            self.memory = Content {
                database: merged.database,
                settings: settings.settings,
            };
            self.revision += 1;
        }
        Ok(Adopted {
            is_target_behind: !merged.remote.is_empty() || settings.is_remote_changed,
            is_target_incomplete: !merged.is_remote_complete || settings.is_remote_changed,
            changes: merged.local,
            log: merged.log,
            revision: Revision(self.revision),
        })
    }

    /// The program ends and starts again.
    pub(crate) fn restart(&mut self) {
        self.note("starts again");
        self.reload();
        self.journal.clear();
    }

    /// The user locks the database and unlocks it again.
    fn reload(&mut self) {
        self.course = Arc::default();
        self.memory = Content::from_file(&self.disk).unwrap();
        self.seen = Checksum::of(&self.disk);
        self.revision = 0;
        self.saved = 0;
    }

    fn ways(&self, fault: Option<Fault>) -> Vec<Way> {
        let way = |place: &usize| Way {
            world: Arc::clone(&self.world),
            place: *place,
            device: self.number,
            fault,
            course: Arc::clone(&self.course),
            before: self.before_call.clone(),
        };
        self.places.iter().map(way).collect()
    }

    fn watch(&self) -> Watch {
        Watch {
            world: Arc::clone(&self.world),
            offset: self.offset,
            course: Arc::clone(&self.course),
        }
    }

    pub(crate) fn sync(&mut self) -> End {
        self.sync_with(NOTHING, None)
    }

    /// Syncs with the open database.
    pub(crate) fn sync_with(&mut self, agreed: Agreed, fault: Option<Fault>) -> End {
        self.note("syncs");
        self.course = Arc::default();
        let mut ways = self.ways(fault);
        let watch = self.watch();
        let known = self.known.clone();
        let world = Arc::clone(&self.world);
        let direct: Vec<bool> = {
            let world = world.lock().unwrap();
            let kinds = self.places.iter().map(|place| world.places[*place].kind);
            kinds.map(|kind| kind.overwrites_directly()).collect()
        };
        let jobs = ways.iter_mut().zip(known).zip(direct);
        let jobs = jobs.map(|((way, known), overwrites_directly)| Job {
            target: way as &mut dyn Target,
            known,
            agreed,
            overwrites_directly,
        });
        let outcome = sync(self, jobs.collect(), 1 << 24, &watch);
        let reports = outcome.targets.into_iter().map(|it| (it.status, it.known));
        self.end(reports.map(Some).collect(), fault)
    }

    /// Syncs, and the network is gone just before the file arrives. What was sent is
    /// remembered.
    pub(crate) fn send_in_vain(&mut self) {
        for at in 2..20 {
            let fault = Fault {
                at,
                wrong: Wrong::Fails(TargetErrorKind::NotReachable),
                then: Then::Dead,
            };
            let mut copy = self.copy_to(&self.world);
            copy.sync_with(NOTHING, Some(fault));
            if copy.known.iter().any(|known| known.sent.is_some()) {
                *self = copy;
                return;
            }
        }
        panic!("nothing is sent");
    }

    /// Sends the working copy while the database is locked.
    pub(crate) fn sync_locked(&mut self) -> End {
        self.sync_locked_with(None)
    }

    pub(crate) fn sync_locked_with(&mut self, fault: Option<Fault>) -> End {
        self.note("sends while it is locked");
        self.course = Arc::default();
        let mut ways = self.ways(fault);
        let watch = self.watch();
        let mut reports = Vec::new();
        for (way, known) in ways.iter_mut().zip(self.known.clone()) {
            let kind = self.world.lock().unwrap().places[way.place].kind;
            let job = Job {
                target: way,
                known,
                agreed: NOTHING,
                overwrites_directly: kind.overwrites_directly(),
            };
            let copy = LockedCopy {
                file: &self.disk,
                is_old_format: false,
            };
            let report = send_while_locked(job, copy, 1 << 24, &watch);
            reports.push(report.map(|report| (report.status, report.known)));
        }
        self.end(reports, fault)
    }

    fn end(&mut self, reports: Vec<Option<(Status, Known)>>, fault: Option<Fault>) -> End {
        let (mut end, is_over) = {
            let course = self.course.lock().unwrap();
            let end = End {
                status: None,
                has_failed: course.has_failed,
                is_double: course.is_double,
            };
            (end, course.is_over)
        };
        if is_over {
            self.note("has ended in the middle");
            if fault.is_some_and(|fault| fault.then == Then::Locked) {
                // The program goes on and knows what it has saved.
                self.reload();
                self.note_saves();
            } else {
                self.restart();
            }
            return end;
        }
        let mut states = Vec::new();
        for (own, report) in self.known.iter_mut().zip(reports) {
            match report {
                Some((status, known)) => {
                    *own = known;
                    states.push(status);
                }
                None => states.push(Status::Synced),
            }
        }
        self.note_saves();
        self.note(&format!("ends: {states:?}"));
        end.status = Some(states);
        end
    }

    /// What is in the working copy.
    pub(crate) fn facts(&self) -> HashSet<Fact> {
        facts(&Content::from_file(&self.disk).unwrap().database)
    }
}

impl Local for Device {
    type Version = Content;

    fn working_copy(&mut self) -> Result<WorkingCopy, WorkingCopyFailed> {
        self.save()?;
        Ok(WorkingCopy {
            checksum: Checksum::of(&self.disk),
            is_old_format: false,
            mark: SaveMark::of(&self.disk),
        })
    }

    fn open(&mut self, file: Vec<u8>, _: &dyn Control) -> keemesh_core::Result<Opened<Content>> {
        let version = Content::from_file(&file)?;
        let times = version.database.entries().flat_map(|entry| {
            let times = entry.current.times.as_ref().unwrap();
            [times.last_modified.get(), times.location_changed.get()]
        });
        let records = version.database.deleted_objects.iter();
        let records = records.flat_map(|all| &all.objects);
        let records = records.map(|record| record.deleted.get());
        let latest = times.chain(records).flatten().max();
        Ok(Opened {
            is_old_format: false,
            latest_change: latest.and_then(Time::to_unix).map(Moment::from_seconds),
            version,
        })
    }

    fn adopt(&mut self, version: Content) -> keemesh_core::Result<Adopted> {
        self.merge(&version)
    }

    fn save(&mut self) -> Result<Saved, WorkingCopyFailed> {
        Device::save(self)?;
        Ok(Saved {
            file: self.disk.clone(),
            is_old_format: false,
            revision: Revision(self.saved),
        })
    }
}
