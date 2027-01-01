//! A device with another program that merges the file at a target into its own
//! state (SYNC-20, SYNC-22).
//!
//! It differs from this program in what can keep both from coming to rest. Where
//! both states are equally new it keeps its own one, it leaves out what it does not
//! keep, and it writes the file after every merge, whether anything is new or not.

use std::{collections::HashSet, sync::Arc};

use keemesh_core::model::{Database, EntryVersion, Group, Time};

use crate::{
    format::Content,
    server::{Condition, DATABASE, Request},
    stage::World,
};

pub(crate) struct OtherProgram {
    /// The target that it uses.
    pub(crate) server: usize,
    /// Its own state.
    pub(crate) content: Content,
    /// The number of its last file.
    pub(crate) file: u64,
}

impl OtherProgram {
    /// The user of it gives the database another name.
    pub(crate) fn rename(&mut self, name: &str, now: Time) {
        let meta = &mut self.content.database.meta;
        if meta.name_changed.get() <= Some(now) {
            meta.name = Some(name.into());
            meta.name_changed = now.into();
        }
    }
}

/// Removes what it does not keep: a second earlier version of the same second,
/// versions beyond the limit, and the tags of groups.
fn leave_out(database: &mut Database) {
    let limit = database.meta.history_max_items();
    let limit = limit.map_or(usize::MAX, |limit| limit.try_into().unwrap());
    let modified = |version: &EntryVersion| version.times.as_ref().unwrap().last_modified.get();
    let mut groups: Vec<&mut Group> = vec![&mut database.root];
    while let Some(group) = groups.pop() {
        group.tags = None;
        for entry in &mut group.entries {
            let Some(history) = &mut entry.history else {
                continue;
            };
            let versions = &mut history.versions;
            let mut seconds = HashSet::new();
            versions.retain(|version| seconds.insert(modified(version)));
            versions.sort_by_key(modified);
            versions.drain(..versions.len().saturating_sub(limit));
        }
        groups.extend(&mut group.groups);
    }
}

impl World {
    /// The other program merges and saves, if there is one.
    pub(crate) fn sync_other_program(&mut self) {
        let Some(mut other) = self.other_program.take() else {
            return;
        };
        let server = other.server;
        let file = self.servers[server].database();
        // It does nothing with a file that it cannot read.
        let content = file.map(|file| self.format.read(&file.content));
        if let Some(Ok(content)) = content {
            // The remote side counts if both are equally new.
            let (merged, settings) = content.merge(&other.content).unwrap();
            other.content = Content {
                database: merged.database,
                settings: settings.settings,
            };
            leave_out(&mut other.content.database);
            other.file += 1;
            let request = Request::Write {
                name: DATABASE.to_owned(),
                content: Arc::new(self.format.write(&other.content, other.file)),
                condition: Condition::Overwrite,
            };
            self.note(|| format!("another program saves at target {server}"));
            // This is no write by the program, so nobody judges it.
            let (now, step) = (self.now, self.step);
            let _ = self.servers[server].carry_out(request, now, step);
        }
        self.other_program = Some(other);
    }
}
