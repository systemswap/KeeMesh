//! The way of a device to a target, with everything that can go wrong on it.

use std::{sync::Arc, time::Duration};

use keemesh_sync::target::{
    Attributes, Capabilities, Condition, Control, Existing, Folder, Listed, Listing, Look, Place,
    Result, Target, TargetError, Version,
};

use crate::{
    device::Device,
    server::{self, DATABASE, File, Late, Request, Sender, moment},
    stage::{World, name_of},
};

/// How a device reaches a target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Protocol {
    /// Whole seconds, a version made of size and time, conditions.
    WebDav,
    /// The same without versions.
    PlainWebDav,
    /// All times, a number for every file, no conditions.
    Share,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Link {
    pub(crate) server: usize,
    pub(crate) protocol: Protocol,
    /// Whether the target tells its time.
    pub(crate) has_clock: bool,
    /// How far the time in the answers is ahead of the one of the files, in
    /// milliseconds.
    pub(crate) is_ahead_by: i64,
    pub(crate) is_writable: bool,
    pub(crate) overwrites_directly: bool,
}

/// What goes wrong with one call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Trouble {
    /// It fails before anything is sent.
    Fails(TargetError),
    /// It is carried out, and the answer is lost.
    NoAnswer,
    /// It is sent, never carried out, and there is no answer.
    Lost,
    /// There is no answer, and it is carried out after some milliseconds.
    Late(i64),
    /// Half of the content is written, and there is no answer.
    Half,
    /// Half of the content is written, and the target says that all is well.
    HalfUnnoticed,
    /// The attributes are those of the version before.
    Stale,
    /// The attributes make no sense.
    Nonsense,
    /// The content is damaged on its way.
    Damaged,
}

/// How often which trouble happens, in a thousand calls.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Rates {
    pub(crate) fails: usize,
    pub(crate) no_answer: usize,
    pub(crate) lost: usize,
    pub(crate) late: usize,
    pub(crate) damaged: usize,
    /// Not at strict targets.
    pub(crate) half: usize,
    /// Not at strict targets.
    pub(crate) lies: usize,
}

/// What a call does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Call {
    LookDatabase,
    LookBeside,
    Load,
    WriteDatabase,
    WriteBeside,
    Rename,
    Delete,
    List,
}

impl Call {
    fn changes_something(self) -> bool {
        use Call::{Delete, Rename, WriteBeside, WriteDatabase};
        matches!(self, WriteDatabase | WriteBeside | Rename | Delete)
    }
}

pub(crate) type Meanwhile = Box<dyn FnOnce(&mut World) + Send>;

/// Something that happens with the next call of a kind.
pub(crate) enum Scripted {
    Trouble(Call, Trouble),
    /// Somebody else does something immediately before it.
    Before(Call, Meanwhile),
    /// The same immediately after it, before the device goes on.
    After(Call, Meanwhile),
    /// The call goes through as if nothing were in the script.
    Nothing(Call),
}

pub(crate) struct Connection<'d> {
    device: &'d Device,
    /// Which of the links of the device it is.
    number: usize,
    link: Link,
    /// The step in which it has certainly known the version at the target the last
    /// time: from its content, or from attributes that prove it.
    last_look: u64,
    /// The attributes of the version that it has loaded last, if they did not tell
    /// that from every other one then. Seeing the same once more says nothing,
    /// however late.
    vague: Option<Attributes>,
    written_beside: u64,
}

impl<'d> Connection<'d> {
    pub(crate) fn new(device: &'d Device, number: usize) -> Self {
        Self {
            device,
            number,
            link: device.links[number],
            last_look: 0,
            vague: None,
            written_beside: 0,
        }
    }

    fn sender(&self, step: u64) -> Sender {
        Sender {
            device: self.device.number,
            way: self.number,
            last_look: self.last_look,
            written_beside: self.written_beside,
            sent: step,
        }
    }

    fn step<R>(
        &mut self,
        call: Call,
        act: impl FnOnce(&mut Self, &mut World, Option<Trouble>) -> Result<R>,
    ) -> Result<R> {
        self.device.maybe_edit();
        if call != Call::Rename {
            self.device.maybe_sleep();
        }
        let device = self.device;
        let link = self.link;
        let result = device.step(|world| {
            world.play_script(call, false);
            world.calls.push((link.server, call));
            let trouble = world.trouble(call, link.server);
            let result = act(self, world, trouble);
            world.is_renaming[device.number] = false;
            device.has_looked.set(call == Call::LookDatabase);
            if matches!(call, Call::WriteBeside | Call::WriteDatabase) {
                let step = world.step;
                let attempts = &mut world.servers[link.server].attempts;
                attempts.insert((device.number, self.number), step);
            }
            if call == Call::WriteBeside {
                self.written_beside = world.step;
            }
            world.note(|| {
                let end = result.as_ref().map(|_| "ok");
                let trouble = trouble.map_or_else(String::new, |it| format!(" [{it:?}]"));
                format!(
                    "device {} target {} {call:?}: {end:?}{trouble}",
                    device.number, link.server
                )
            });
            world.play_script(call, true);
            result
        });
        self.device.note_call();
        // The program has ended here. Nothing that it still does has an effect.
        result.unwrap_or(Err(TargetError::Cancelled))
    }

    /// Sends a request that changes something.
    fn send(&mut self, call: Call, request: Request) -> Result<()> {
        self.step(call, |this, world, trouble| {
            let server = this.link.server;
            let sender = this.sender(world.step);
            let halved = |request: Request| match request {
                Request::Write {
                    name,
                    content,
                    condition,
                } => Request::Write {
                    name,
                    content: Arc::new(content[..content.len() / 2].to_vec()),
                    condition,
                },
                other => other,
            };
            match trouble {
                Some(Trouble::Fails(error)) => return Err(error),
                Some(Trouble::Lost) => {}
                Some(Trouble::NoAnswer) => {
                    let _ = world.request(server, request, sender);
                }
                Some(Trouble::Late(milliseconds)) => {
                    let due = world.now + milliseconds;
                    world.note(|| format!("  {} will be late", name_of(&request)));
                    world.servers[server].late.push(Late {
                        due,
                        request,
                        sender,
                    });
                }
                Some(Trouble::Half) => {
                    let _ = world.request(server, halved(request), sender);
                }
                Some(Trouble::HalfUnnoticed) => {
                    return world.request(server, halved(request), sender);
                }
                _ => return world.request(server, request, sender),
            }
            Err(TargetError::Unknown)
        })
    }

    fn attributes(&self, world: &World, file: &File) -> Attributes {
        let place = &world.servers[self.link.server];
        let is_share = self.link.protocol == Protocol::Share;
        let modified = if is_share {
            file.modified
        } else {
            file.modified - file.modified.rem_euclid(1000)
        };
        Attributes {
            size: Some(file.content.len().try_into().unwrap()),
            modified: Some(moment(modified)),
            changed: is_share.then_some(moment(file.changed)),
            id: is_share.then_some(file.id.into()),
            version: (self.link.protocol == Protocol::WebDav).then(|| Version {
                value: server::Server::version(file),
                is_weak: place.is_weak(file, world.now),
            }),
        }
    }

    /// Whether the attributes of the database tell it from every other version.
    fn can_tell(&self, world: &World, file: Option<&File>) -> bool {
        let needed = match self.link.protocol {
            Protocol::Share => 3000,
            Protocol::WebDav | Protocol::PlainWebDav => 600_000,
        };
        let clock = world.servers[self.link.server].clock(world.now);
        file.is_none_or(|file| clock - file.changed.max(file.modified) >= needed)
    }

    fn clock(&self, world: &World) -> Option<keemesh_sync::target::Moment> {
        let clock = world.servers[self.link.server].clock(world.now) + self.link.is_ahead_by;
        self.link.has_clock.then(|| match self.link.protocol {
            Protocol::WebDav | Protocol::PlainWebDav => moment(clock - clock.rem_euclid(1000)),
            Protocol::Share => moment(clock),
        })
    }
}

impl World {
    fn play_script(&mut self, call: Call, is_over: bool) {
        let is_next = |it: &mut Scripted| match it {
            Scripted::Before(when, _) => *when == call && !is_over,
            Scripted::After(when, _) => *when == call && is_over,
            Scripted::Trouble(..) | Scripted::Nothing(_) => false,
        };
        while let Some(Scripted::Before(_, meanwhile) | Scripted::After(_, meanwhile)) =
            pop_first_if(&mut self.script, is_next)
        {
            meanwhile(self);
        }
    }

    fn trouble(&mut self, call: Call, server: usize) -> Option<Trouble> {
        match self.script.first() {
            Some(Scripted::Trouble(when, trouble)) if *when == call => {
                let trouble = *trouble;
                self.script.remove(0);
                return Some(trouble);
            }
            Some(Scripted::Nothing(when)) if *when == call => {
                self.script.remove(0);
                return None;
            }
            _ => {}
        }
        let rates = self.rates;
        let is_strict = self.servers[server].is_strict;
        let is_write = matches!(call, Call::WriteDatabase | Call::WriteBeside);
        let is_look = matches!(call, Call::LookDatabase | Call::LookBeside);
        let changes = call.changes_something();
        let rng = &mut self.rng;
        if rng.permille(rates.fails) {
            use TargetError::{Full, NotAllowed, NotReachable, Refused, SignInRefused};
            let errors = [
                NotReachable,
                NotReachable,
                NotReachable,
                SignInRefused,
                Refused,
                NotAllowed,
                Full,
            ];
            return Some(Trouble::Fails(rng.one_of(&errors)));
        }
        if changes && rng.permille(rates.no_answer) {
            return Some(Trouble::NoAnswer);
        }
        if changes && rng.permille(rates.lost) {
            return Some(Trouble::Lost);
        }
        if changes && rng.permille(rates.late) {
            let end = rng.one_of(&[200, 3000, 60_000]);
            return Some(Trouble::Late(rng.milliseconds(end)));
        }
        if is_write && !is_strict && rng.permille(rates.half) {
            return Some(rng.one_of(&[Trouble::Half, Trouble::HalfUnnoticed]));
        }
        if is_look && !is_strict && rng.permille(rates.lies) {
            return Some(rng.one_of(&[Trouble::Stale, Trouble::Nonsense]));
        }
        if call == Call::Load && rng.permille(rates.damaged) {
            return Some(Trouble::Damaged);
        }
        None
    }
}

fn pop_first_if<T>(items: &mut Vec<T>, condition: impl FnOnce(&mut T) -> bool) -> Option<T> {
    let is_next = items.first_mut().is_some_and(condition);
    is_next.then(|| items.remove(0))
}

fn name_at(place: Place<'_>) -> &str {
    match place {
        Place::Database => DATABASE,
        Place::Beside(name) => name,
    }
}

impl Target for Connection<'_> {
    fn name(&self) -> &str {
        DATABASE
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            checks_versions: self.link.protocol == Protocol::WebDav,
            is_writable: self.link.is_writable && !self.device.is_read_only.get(),
            needs_extension: self.link.protocol == Protocol::WebDav,
        }
    }

    fn look(&mut self, place: Place<'_>, _: &dyn Control) -> Result<Option<Look>> {
        let call = match place {
            Place::Database => Call::LookDatabase,
            Place::Beside(_) => Call::LookBeside,
        };
        self.step(call, |this, world, trouble| {
            if let Some(Trouble::Fails(error)) = trouble {
                return Err(error);
            }
            let server = &world.servers[this.link.server];
            let clock = this.clock(world);
            let look = |file: &File| Look {
                attributes: this.attributes(world, file),
                clock,
            };
            let file = server.files.get(name_at(place));
            if trouble == Some(Trouble::Stale)
                && place == Place::Database
                && let Some(past) = server.past.last()
            {
                let look = look(&past.file);
                world.is_lied_to[this.device.number] = true;
                return Ok(Some(look));
            }
            let mut look = file.map(look);
            if trouble == Some(Trouble::Nonsense)
                && let Some(look) = &mut look
            {
                look.attributes.size = Some(7);
                look.attributes.modified = None;
                world.is_lied_to[this.device.number] = true;
            } else if place == Place::Database && this.can_tell(world, file) {
                let seen = look.as_ref().map(|look| &look.attributes);
                let is_vague = this.vague.as_ref().zip(seen);
                if !is_vague.is_some_and(|(loaded, seen)| loaded.is_same(seen)) {
                    this.last_look = world.step;
                }
            }
            Ok(look)
        })
    }

    fn load(&mut self, place: Place<'_>, limit: u64, _: &dyn Control) -> Result<Vec<u8>> {
        self.step(Call::Load, |this, world, trouble| {
            if let Some(Trouble::Fails(error)) = trouble {
                return Err(error);
            }
            let file = world.servers[this.link.server].files.get(name_at(place));
            let is_clear = this.can_tell(world, file);
            let file = file.ok_or(TargetError::Missing)?;
            this.vague = (!is_clear).then(|| this.attributes(world, file));
            let mut content = file.content.to_vec();
            let server = &mut world.servers[this.link.server];
            server.loads += u64::from(place == Place::Database);
            this.last_look = world.step;
            if u64::try_from(content.len()).unwrap() > limit {
                return Err(TargetError::TooLarge);
            }
            if trouble == Some(Trouble::Damaged) && !content.is_empty() {
                // Never twice in the same way, or nobody could tell it from a
                // file that is damaged at the target.
                world.damages += 1;
                content.truncate(content.len() / 2);
                content.extend(world.damages.to_le_bytes());
            }
            Ok(content)
        })
    }

    fn write(
        &mut self,
        place: Place<'_>,
        content: &[u8],
        condition: Condition<'_>,
        _: &dyn Control,
    ) -> Result<()> {
        let call = match place {
            Place::Database => Call::WriteDatabase,
            Place::Beside(_) => Call::WriteBeside,
        };
        let condition = match condition {
            Condition::IfMissing => server::Condition::IfMissing,
            Condition::IfVersion(version) => {
                assert!(self.capabilities().checks_versions);
                server::Condition::IfVersion(version.value.clone())
            }
            Condition::OverwriteUnseen => {
                assert!(self.link.overwrites_directly);
                server::Condition::Overwrite
            }
        };
        let request = Request::Write {
            name: name_at(place).to_owned(),
            content: Arc::new(content.to_vec()),
            condition,
        };
        self.send(call, request)
    }

    fn rename(
        &mut self,
        from: Place<'_>,
        to: Place<'_>,
        existing: Existing,
        _: &dyn Control,
    ) -> Result<()> {
        assert!(!self.link.overwrites_directly || from == Place::Database);
        let request = Request::Rename {
            from: name_at(from).to_owned(),
            to: name_at(to).to_owned(),
            replaces: existing == Existing::Replace,
        };
        self.send(Call::Rename, request)
    }

    fn delete(&mut self, place: Place<'_>, _: &dyn Control) -> Result<()> {
        assert_ne!(place, Place::Database, "the database is never deleted");
        let request = Request::Delete {
            name: name_at(place).to_owned(),
        };
        self.send(Call::Delete, request)
    }

    fn list(&mut self, _: Folder, _: &dyn Control) -> Result<Listing> {
        self.step(Call::List, |this, world, trouble| {
            if let Some(Trouble::Fails(error)) = trouble {
                return Err(error);
            }
            let files = world.servers[this.link.server].files.iter();
            let items = files.map(|(name, file)| Listed {
                name: name.clone(),
                is_folder: false,
                size: Some(file.content.len().try_into().unwrap()),
                modified: Some(moment(file.modified)),
            });
            Ok(Listing {
                items: items.collect(),
                clock: this.clock(world),
            })
        })
    }
}

/// Lets the time of the world pass while a device waits.
pub(crate) fn pause(device: &Device, duration: Duration) {
    let milliseconds = i64::try_from(duration.as_millis()).unwrap() + 1;
    let _ = device.step(|world| {
        world.now += milliseconds;
        world.let_late_requests_happen();
        world.note(|| format!("device {} waits {duration:?}", device.number));
    });
}
