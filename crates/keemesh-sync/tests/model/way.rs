//! The way of a device to a place, on which calls go wrong, and its clock.

use std::{
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

use keemesh_core::crypto::{self, Progress};
use keemesh_sync::target::{
    Capabilities, Condition, Control, Existing, Folder, Listed, Listing, Look, Moment, Place as At,
    Result, Target, TargetError,
};

use crate::{
    faults::{Fault, Part, Then, Wrong, is_double, of_question},
    place::{Change, DATABASE, File, Kind, OnlyIf, World, content_of, moment, short},
};

/// How long a call takes, in milliseconds.
const CALL: i64 = 40;

/// What both ends of a sync know of it.
#[derive(Debug, Default)]
pub(crate) struct Course {
    pub(crate) calls: usize,
    pub(crate) is_dead: bool,
    /// The program has ended or the database was locked.
    pub(crate) is_over: bool,
    /// Whether the fault has happened.
    pub(crate) has_failed: bool,
    /// Whether another fault in this call would be exactly the same.
    pub(crate) is_double: bool,
}

pub(crate) type Before = Arc<dyn Fn(usize, &str) + Send + Sync>;

/// The way of a device to a place, for one sync.
pub(crate) struct Way {
    pub(crate) world: Arc<Mutex<World>>,
    pub(crate) place: usize,
    pub(crate) device: usize,
    pub(crate) fault: Option<Fault>,
    pub(crate) course: Arc<Mutex<Course>>,
    /// Called before every call with what it is going to do, without any lock.
    pub(crate) before: Option<Before>,
}

impl Way {
    fn world(&self) -> MutexGuard<'_, World> {
        self.world.lock().unwrap()
    }

    /// Begins a call. Returns what goes wrong with it.
    fn begin(&self, what: &str) -> Result<Wrong> {
        if let Some(before) = &self.before {
            before(self.device, what);
        }
        let mut course = self.course.lock().unwrap();
        if course.is_over {
            return Err(TargetError::Cancelled);
        }
        if course.is_dead {
            return Err(TargetError::NotReachable);
        }
        let number = course.calls;
        course.calls += 1;
        let mut world = self.world();
        world.now += CALL;
        world.calls += 1;
        world.let_late_changes_happen(false);
        let fault = self.fault.filter(|fault| fault.at == number);
        let wrong = fault.map_or(Wrong::Nothing, |fault| {
            course.has_failed = true;
            course.is_double = is_double(what, fault);
            match fault.then {
                Then::Good => {}
                Then::Dead => course.is_dead = true,
                Then::Crash | Then::Locked => course.is_over = true,
            }
            fault.wrong
        });
        let note = fault.map_or_else(String::new, |fault| {
            format!("  <-- {:?}, {:?}", fault.wrong, fault.then)
        });
        let line = format!("  device {} {what}{note}", self.device);
        world.trace.push(line);
        Ok(wrong)
    }

    fn send(&self, change: Change) -> Result<()> {
        let wrong = self.begin(&short(&change))?;
        let mut world = self.world();
        let (now, calls) = (world.now, world.calls);
        let place = &mut world.places[self.place];
        let by = self.device;
        let part_of = |change: &Change, part: Part, kind: Kind| match change {
            // The old file stays as a whole where that is so.
            Change::Write { name, .. } if name == DATABASE && !kind.loses_old_file() => None,
            Change::Write {
                name,
                content,
                only_if,
            } => Some(Change::Write {
                name: name.clone(),
                content: Arc::new(part.of(content)),
                only_if: only_if.clone(),
            }),
            _ => None,
        };
        // With 0 at the very end.
        let before = |after: u64| (after > 0).then_some(calls + after);
        let result = match wrong {
            Wrong::Nothing | Wrong::Old | Wrong::Short(_) | Wrong::Page => {
                place.change(change, by, now)
            }
            Wrong::Fails(error) => Err(error.error()),
            Wrong::NoAnswer => {
                let _ = place.change(change, by, now);
                Err(TargetError::Unknown)
            }
            Wrong::Late(after) => {
                place.change_later(before(after), change, by);
                Err(TargetError::Unknown)
            }
            Wrong::Part(part) => {
                let whole = content_of(&change);
                if let Some(part) = part_of(&change, part, place.kind) {
                    let _ = place.change_with(part, whole, by, now);
                }
                Err(TargetError::Unknown)
            }
            Wrong::Slowly(part, after) => {
                // The rest belongs to the same request, whose condition was checked
                // before the first byte.
                let whole = match &change {
                    Change::Write { name, content, .. } => Change::Write {
                        name: name.clone(),
                        content: Arc::clone(content),
                        only_if: OnlyIf::Nothing,
                    },
                    other => other.clone(),
                };
                match part_of(&change, part, place.kind) {
                    Some(part) => {
                        let sent = content_of(&change);
                        let result = place.change_with(part, sent, by, now);
                        if result.is_ok() {
                            place.change_later(before(after), whole, by);
                        }
                    }
                    None => place.change_later(before(after), change, by),
                }
                Err(TargetError::Unknown)
            }
            Wrong::WellButLate(after) => {
                place.change_later(before(after), change, by);
                Ok(())
            }
            Wrong::Lie => Ok(()),
            Wrong::FullInTheMiddle(part) => {
                let whole = content_of(&change);
                if let Some(part) = part_of(&change, part, place.kind) {
                    let _ = place.change_with(part, whole, by, now);
                }
                Err(TargetError::Full)
            }
        };
        world.trace.push(format!("      {result:?}"));
        result
    }

    /// The database as it seems to be.
    fn seen(&self, world: &World, name: &str, wrong: Wrong) -> Option<File> {
        let place = &world.places[self.place];
        match wrong {
            Wrong::Old if name == DATABASE && place.before.is_some() => place.before.clone(),
            _ => place.files.get(name).cloned(),
        }
    }
}

fn name_of(place: At<'_>) -> String {
    match place {
        At::Database => DATABASE.to_owned(),
        At::Beside(name) => name.to_owned(),
    }
}

impl Target for Way {
    fn name(&self) -> &str {
        DATABASE
    }

    fn capabilities(&self) -> Capabilities {
        let kind = self.world().places[self.place].kind;
        Capabilities {
            checks_versions: kind.has_versions(),
            writes_in_place: matches!(kind, Kind::Versions | Kind::Cloud),
            is_writable: true,
            needs_extension: !kind.is_share(),
        }
    }

    fn look(&mut self, place: At<'_>, _: &dyn Control) -> Result<Option<Look>> {
        let name = name_of(place);
        let what = if name == DATABASE {
            "database"
        } else {
            "beside"
        };
        let wrong = self.begin(&format!("look {what}"))?;
        if let Some(error) = of_question(wrong) {
            return Err(error);
        }
        let world = self.world();
        let place = &world.places[self.place];
        let clock = moment(place.offset + world.now);
        // The answers of a server have whole seconds.
        let clock = if place.kind.is_share() {
            clock
        } else {
            Moment::from_seconds(clock.seconds())
        };
        let file = self.seen(&world, &name, wrong);
        Ok(file.map(|file| Look {
            attributes: place.look(&file),
            clock: Some(clock),
        }))
    }

    fn load(&mut self, place: At<'_>, _: u64, _: &dyn Control) -> Result<Vec<u8>> {
        let name = name_of(place);
        let wrong = self.begin("load")?;
        if let Some(error) = of_question(wrong) {
            return Err(error);
        }
        let world = self.world();
        let file = self
            .seen(&world, &name, wrong)
            .ok_or(TargetError::Missing)?;
        Ok(match wrong {
            Wrong::Short(part) => part.of(&file.content),
            Wrong::Page => b"<html><body>Please sign in</body></html>".to_vec(),
            _ => file.content.to_vec(),
        })
    }

    fn write(
        &mut self,
        place: At<'_>,
        content: &[u8],
        condition: Condition<'_>,
        _: &dyn Control,
    ) -> Result<()> {
        self.send(Change::Write {
            name: name_of(place),
            content: Arc::new(content.to_vec()),
            only_if: match condition {
                Condition::IfMissing => OnlyIf::Missing,
                Condition::IfVersion(version) => OnlyIf::Version(version.value.clone()),
                Condition::OverwriteUnseen => OnlyIf::Nothing,
            },
        })
    }

    fn rename(
        &mut self,
        from: At<'_>,
        to: At<'_>,
        existing: Existing,
        _: &dyn Control,
    ) -> Result<()> {
        self.send(Change::Rename {
            from: name_of(from),
            to: name_of(to),
            replaces: existing == Existing::Replace,
        })
    }

    fn delete(&mut self, place: At<'_>, _: &dyn Control) -> Result<()> {
        self.send(Change::Delete {
            name: name_of(place),
        })
    }

    fn list(&mut self, _: Folder, _: &dyn Control) -> Result<Listing> {
        let wrong = self.begin("list")?;
        if let Some(error) = of_question(wrong) {
            return Err(error);
        }
        let world = self.world();
        let place = &world.places[self.place];
        let clock = Some(Moment::from_seconds(
            (world.now + place.offset).div_euclid(1000),
        ));
        let items = place.files.iter().map(|(name, file)| {
            let look = place.look(file);
            Listed {
                name: name.clone(),
                is_folder: false,
                size: look.size,
                modified: look.modified,
            }
        });
        Ok(Listing {
            items: items.collect(),
            clock,
        })
    }
}

/// The clock and the patience of a device.
pub(crate) struct Watch {
    pub(crate) world: Arc<Mutex<World>>,
    /// The difference of its clock to the real time, in milliseconds.
    pub(crate) offset: i64,
    pub(crate) course: Arc<Mutex<Course>>,
}

impl crypto::Control for Watch {
    fn is_cancelled(&self) -> bool {
        self.course.lock().unwrap().is_over
    }

    fn progress(&self, _: Progress) {}
}

impl Control for Watch {
    fn now(&self) -> Moment {
        moment(self.world.lock().unwrap().now + self.offset)
    }

    fn uptime(&self) -> Duration {
        let now = self.world.lock().unwrap().now;
        Duration::from_millis(u64::try_from(now).unwrap())
    }

    fn pause(&self, duration: Duration) {
        let time = i64::try_from(duration.as_millis()).unwrap();
        self.world.lock().unwrap().now += time.max(1);
    }
}
