//! What users, other programs and accidents do.

use std::sync::Arc;

use keemesh_core::{
    crypto::Cipher,
    edit::{
        GroupProperties, add_entry, add_group, change_entry, change_group, delete_permanently,
        move_to, note_settings_change, set_colour, set_name,
    },
    model::{Database, EntryVersion, Time, Uuid},
    secret::SharedText,
};
use keemesh_sync::{
    decide::Agreed,
    fingerprint::{Checksum, Known},
    status::Status,
};

use crate::{
    contents::{Entered, Ledger, Removed},
    device::{Device, State},
    server::{Condition, DATABASE, Request},
    support::rng::Rng,
};

fn uuid(rng: &mut Rng) -> Uuid {
    let numbers = [rng.number(), rng.number()].map(u64::to_le_bytes);
    Uuid::from_bytes(numbers.concat().try_into().unwrap())
}

pub(crate) fn text(rng: &mut Rng) -> String {
    format!("text {:016x}", rng.number())
}

/// The permission for everything that needs one.
pub(crate) const EVERYTHING: Agreed = Agreed {
    create_again: true,
    replace_unreadable: true,
    other_clock: true,
    conversion: true,
};

/// One more group. The identifier comes from the random numbers of the test.
pub(crate) fn new_group(database: &mut Database, parent: Uuid, rng: &mut Rng, now: Time) {
    let properties = GroupProperties {
        name: SharedText::from(text(rng)),
        tags: vec![SharedText::from("tag")],
        ..GroupProperties::default()
    };
    let group = add_group(database, parent, &properties, now).unwrap();
    database.group_mut(group).unwrap().uuid = uuid(rng);
}

/// The user enters a new text. It is not saved yet.
pub(crate) fn new_entry(device: &Device, text: &str) {
    let now = device.time();
    {
        let mut rng = device.rng.borrow_mut();
        let mut state = device.state.borrow_mut();
        let root = state.memory.database.root.uuid;
        state.add_entry(root, uuid(&mut rng), text.to_owned(), now);
        state.revision += 1;
    }
    device.publish();
}

impl State {
    fn add_entry(&mut self, group: Uuid, entry: Uuid, text: String, now: Time) {
        let database = &mut self.memory.database;
        let mut version = EntryVersion::with_uuid(entry);
        version.set_field("Title", text.clone().into(), false);
        add_entry(database, group, version, now).unwrap();
        let time = time_of(database, entry);
        self.not_saved.entered.push(Entered { entry, text, time });
    }
}

impl Device {
    /// The user changes something, and the change is saved, sometimes only with
    /// the next one.
    pub(crate) fn edit(&self) {
        let now = self.time();
        let mut rng = self.rng.borrow_mut();
        let rng = &mut *rng;
        let mut state = self.state.borrow_mut();
        let state = &mut *state;
        let database = &mut state.memory.database;
        let groups: Vec<Uuid> = database.groups().map(|group| group.uuid).collect();
        let entries: Vec<Uuid> = database.entries().map(|entry| entry.uuid()).collect();
        let group = rng.one_of(&groups);
        let has_entries = !entries.is_empty();
        match rng.below(22) {
            0..4 if entries.len() < 12 => {
                state.add_entry(group, uuid(rng), text(rng), now);
            }
            0..13 if has_entries => {
                let entry = rng.one_of(&entries);
                let mut version = database.entry(entry).unwrap().current.clone();
                let text = text(rng);
                let field = rng.one_of(&["Title", "Password", "Notes"]);
                version.set_field(field, text.clone().into(), field == "Password");
                assert!(change_entry(database, entry, version, now).unwrap());
                let time = time_of(database, entry);
                state.not_saved.entered.push(Entered { entry, text, time });
            }
            13 if groups.len() < 6 => new_group(database, group, rng, now),
            14 => {
                let mut properties = GroupProperties::of(database.group(group).unwrap()).unwrap();
                properties.name = text(rng).into();
                change_group(database, group, &properties, now).unwrap();
            }
            15 | 16 if has_entries => {
                let entry = rng.one_of(&entries);
                move_to(database, entry, group, None, now).unwrap();
            }
            17 => {
                // Not every group can go into every other one.
                let _ = move_to(database, rng.one_of(&groups), group, None, now);
            }
            18 if has_entries => {
                let entry = rng.one_of(&entries);
                delete_permanently(database, entry, now).unwrap();
                let records = database.deleted_objects.iter().flat_map(|all| &all.objects);
                let mut records = records.filter(|record| record.uuid == entry);
                let time = records.next_back().unwrap().deleted.get().unwrap();
                state.not_saved.removed.push(Removed { entry, time });
            }
            19 => {
                let settings = &mut state.memory.settings;
                settings.cipher = match settings.cipher {
                    Cipher::Aes256 => Cipher::ChaCha20,
                    _ => Cipher::Aes256,
                };
                note_settings_change(database, now);
            }
            // Several devices change these in the same second (SYNC-20).
            20 => {
                let now = same_for_all(now);
                assert_eq!(set_name(database, &text(rng), now), Ok(true));
            }
            21 => {
                let colour = [0, 1, 2].map(|_| u8::try_from(rng.below(256)).unwrap());
                set_colour(database, Some(colour), same_for_all(now));
            }
            _ => return,
        }
        state.revision += 1;
    }

    /// The user goes on working while a sync runs.
    pub(crate) fn maybe_edit(&self) {
        let (happens, is_saved) = {
            let mut rng = self.rng.borrow_mut();
            (rng.permille(self.edits.get()), rng.below(2) == 0)
        };
        if !happens || self.has_ended.get() {
            return;
        }
        self.edit();
        self.publish();
        if is_saved {
            let _ = self.save();
        }
    }

    /// Starts the program again. It knows what is on the medium.
    pub(crate) fn restart(&self) {
        self.has_ended.set(false);
        self.ends_in.set(None);
        {
            let mut state = self.state.borrow_mut();
            state.memory = self.format.read(&state.disk).unwrap().as_ref().clone();
            state.last_seen = Checksum::of(&state.disk);
            state.revision = 0;
            state.saved_revision = 0;
            state.not_saved = Ledger::default();
        }
        self.publish();
        let _ = self.step(|world| world.note(|| format!("device {} starts", self.number)));
    }

    /// Somebody puts an older working copy back. If the program does not run,
    /// what only this device had is gone.
    ///
    /// A running program does not end by accident before it has noticed. That
    /// would be the same as if it did not run.
    pub(crate) fn put_back_older_copy(&self, is_running: bool) {
        if is_running {
            self.ends_in.set(None);
            self.is_full.set(false);
        }
        let files = self.step(|world| world.holdings[self.number].files.clone());
        let Some(files) = files else {
            return;
        };
        let file = self.rng.borrow_mut().one_of(&files);
        let content = self.format.read(&file).unwrap();
        let _ = self.step(|world| {
            self.state.borrow_mut().disk.clone_from(&file);
            world.note(|| {
                let state = if is_running { "running" } else { "not running" };
                format!("device {} gets an older working copy, {state}", self.number)
            });
            if !is_running {
                world.forget_what_only(self.number);
                if !world.is_ledger_void && world.servers.iter().any(|it| !it.is_strict) {
                    world.is_ledger_void = true;
                    world.note(|| "from now on something can be gone for good".to_owned());
                }
            }
            world.holdings[self.number].disk = content;
        });
        if is_running {
            let _ = self.save();
        }
    }

    /// An older configuration comes back, for example from its own backup
    /// (CFG-04).
    pub(crate) fn put_back_older_config(&self) {
        let _ = self.step(|world| {
            let mut state = self.state.borrow_mut();
            let all = &state.old_configs;
            if all.is_empty() {
                return;
            }
            let config = self.rng.borrow_mut().one_of(all);
            state.config = config;
            world.note(|| format!("device {} gets an older configuration", self.number));
        });
    }

    /// The device breaks down although it was in sync, and a new one takes its
    /// place. It begins with the file at the target. At a strict target nothing
    /// may be lost by that.
    pub(crate) fn be_replaced(&self) {
        let _ = self.step(|world| {
            let mut state = self.state.borrow_mut();
            let checksum = Checksum::of(&state.disk);
            let is_synced = |number: usize| {
                state.status[number] == Status::Synced
                    && state.config[number].arrived == Some(checksum)
            };
            let number = (0..self.links.len()).find(|number| is_synced(*number));
            let has_all = state.is_saved() && state.last_seen == checksum;
            let (Some(number), true) = (number, has_all) else {
                return;
            };
            let server = self.links[number].server;
            let Some(file) = world.servers[server].database() else {
                return;
            };
            let file = file.content.to_vec();
            world.note(|| format!("device {} breaks and is replaced", self.number));
            let content = self.format.read(&file).unwrap();
            state.memory = content.as_ref().clone();
            state.last_seen = Checksum::of(&file);
            state.revision = 0;
            state.saved_revision = 0;
            state.config = vec![Known::default(); self.links.len()];
            state.old_configs.clear();
            state.status = vec![Status::Pending; self.links.len()];
            state.disk.clone_from(&file);
            let holding = &mut world.holdings[self.number];
            holding.memory = Arc::clone(&content);
            holding.disk = content;
            holding.files = vec![file];
        });
    }

    /// The clock of a target is set. At a strict target it only goes forward: a
    /// time that comes twice would be a wrong answer.
    ///
    /// This does not happen while a new file waits there for its place. After a
    /// step forward it would seem to have waited for longer, and if it has the
    /// size and the time of the present one, nothing tells them apart.
    pub(crate) fn set_clock_of_target(&self) {
        let link = self.rng.borrow_mut().one_of(&self.links);
        let _ = self.step(|world| {
            let server = &mut world.servers[link.server];
            if server.files.len() > 1 || !server.late.is_empty() {
                return;
            }
            let steps = [1500, 60_000, 7_200_000, -1500, -60_000, -7_200_000];
            let steps = if server.is_strict {
                &steps[..3]
            } else {
                &steps
            };
            server.offset += self.rng.borrow_mut().one_of(steps);
            let offset = server.offset;
            world.note(|| format!("the clock of target {} is at {offset}", link.server));
        });
    }

    /// Somebody deletes the database at a target, or puts an older one there by
    /// hand.
    pub(crate) fn meddle(&self) {
        let link = self.rng.borrow_mut().one_of(&self.links);
        let _ = self.step(|world| {
            let server = &world.servers[link.server];
            let is_deletion = self.rng.borrow_mut().below(2) == 0;
            let past: Vec<_> = server.past.iter().map(|past| &past.file.content).collect();
            let request = if is_deletion || past.is_empty() {
                Request::Delete {
                    name: DATABASE.to_owned(),
                }
            } else {
                Request::Write {
                    name: DATABASE.to_owned(),
                    content: Arc::clone(self.rng.borrow_mut().one_of(&past)),
                    condition: Condition::Overwrite,
                }
            };
            world.note(|| format!("somebody meddles with target {}", link.server));
            // This is no write by the program, so nobody judges it.
            let (now, step) = (world.now, world.step);
            let _ = world.servers[link.server].carry_out(request, now, step);
        });
    }
}

/// A time that is the same one on all devices for some minutes.
pub(crate) fn same_for_all(now: Time) -> Time {
    Time::from_seconds(now.seconds() / 900 * 900)
}

fn time_of(database: &Database, entry: Uuid) -> Time {
    let times = database.entry(entry).unwrap().current.times.as_ref();
    times.unwrap().last_modified.get().unwrap()
}
