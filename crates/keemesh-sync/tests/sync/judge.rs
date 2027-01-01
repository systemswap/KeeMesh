//! What must hold at every moment, seen from outside.
//!
//! These rules know what really happens at the targets. The procedure does not:
//! it only has the answers.

use std::sync::Arc;

use keemesh_sync::{
    fingerprint::{Checksum, SaveMark},
    procedure::Report,
    status::Status,
};

use crate::{
    format::{HEADER, has_all_of, lacks, needs_nothing},
    server::{DATABASE, File, Late, Request, Sender},
    stage::World,
};

impl World {
    /// Whether one file has everything that is in another one and was not
    /// deleted later.
    fn contains(&self, file: &[u8], other: &[u8]) -> bool {
        let format = &self.format;
        format.contains(file, other)
            || has_all_of(
                &format.read(file).unwrap(),
                &self.ledger.without_removed(&format.read(other).unwrap()),
            )
    }

    /// A version may be replaced only by one that contains it (SYNC-26), and one
    /// that nobody can read is never replaced (SYNC-29a), unless it is what has
    /// arrived of a file from the same device. Then the new one has to contain that.
    ///
    /// There is one exception. At a target that does not check versions, another
    /// device can write between the last look and the renaming. The last look
    /// comes after the new file is complete, so every version counts that was
    /// there before that. At a strict target every version counts.
    ///
    /// Half a file never takes the place of a whole one by renaming: that can be
    /// seen before. If a direct write breaks off, nobody can help it.
    pub(crate) fn judge_replacement(
        &mut self,
        server: usize,
        old: &File,
        sender: Sender,
        is_renaming: bool,
    ) {
        let place = &self.servers[server];
        let Some(new) = place.database() else {
            return;
        };
        let last_look = if self.is_lied_to[sender.device] {
            sender.last_look
        } else {
            sender.last_look.max(sender.written_beside)
        };
        if new.content == old.content || !(place.is_strict || old.since <= last_look) {
            return;
        }
        let format = &self.format;
        let new_content = Arc::clone(&new.content);
        let problem = match (format.read(&old.content), format.read(&new.content)) {
            (Err(_), new) => match self.sent_by(sender.device, &old.content) {
                None => "a file that nobody can read was overwritten".to_owned(),
                Some(whole) if new.is_ok() && !self.contains(&new_content, whole) => {
                    "what has arrived only in part is not in the next file".to_owned()
                }
                Some(_) => return,
            },
            (Ok(gone), Ok(there)) if !self.contains(&new.content, &old.content) => {
                let lacks = lacks(&there, &gone);
                format!("a version was overwritten that was not merged ({lacks})")
            }
            (Ok(_), Err(_)) if is_renaming => {
                "half a file has taken the place of a whole one".to_owned()
            }
            _ => return,
        };
        self.fail(format!(
            "{problem}: target {server}, by device {}",
            sender.device
        ));
    }

    /// The whole of a file that this device has made, of which perhaps only a part is
    /// there. If that ends in the header, it has no content that anybody could lose, and
    /// any file will do.
    fn sent_by(&self, device: usize, part: &[u8]) -> Option<&[u8]> {
        let mark = SaveMark::of(part);
        let is_nothing = mark.is_none() && part.len() < HEADER;
        let files = self.holdings[device].files.iter();
        let mut files = files.filter(|file| is_nothing || SaveMark::of(file) == mark);
        files.next().map(Vec::as_slice)
    }

    /// Only a damaged file is moved out of the way (SYNC-29a).
    pub(crate) fn judge_removal(&mut self, server: usize, request: &Request, sender: Sender) {
        let file = match request {
            Request::Rename { from, .. } => self.servers[server].files.get(from),
            _ => None,
        };
        let is_good =
            |file: &File| file.since <= sender.last_look && self.format.read(&file.content).is_ok();
        if matches!(request, Request::Rename { from, .. } if from == DATABASE)
            && file.is_some_and(is_good)
        {
            let device = sender.device;
            self.fail(format!(
                "a good file was moved away: target {server}, by device {device}"
            ));
        }
    }

    /// A renaming whose answer was lost is called back before the next attempt
    /// (SYNC-29b). If it still happens after that, it replaces or removes a
    /// version that nobody has compared.
    ///
    /// A later sync knows nothing of a request that could not be called back.
    pub(crate) fn judge_late_request(&mut self, server: usize, late: &Late) {
        let Request::Rename { from, to, replaces } = &late.request else {
            // The target checks the condition of a write itself. Nobody can call
            // back one without a condition (SYNC-26b).
            return;
        };
        let place = &self.servers[server];
        let has_effect =
            place.files.contains_key(from) && (*replaces || !place.files.contains_key(to));
        let Sender {
            device, way, sent, ..
        } = late.sender;
        let is_same_sync = sent > self.sync_began[device];
        let attempt = place.attempts.get(&(device, way));
        if has_effect && is_same_sync && attempt.is_some_and(|step| *step > sent) {
            self.fail(format!(
                "a renaming happened that was given up: target {server}, by device {device}"
            ));
        }
    }

    /// A target that counts as synced was so at some time during the sync, with
    /// the working copy that has arrived. `start` is the step in which the sync
    /// began, and `before` the working copy that had arrived until then. What another
    /// program has left out of that one is not written again.
    pub(crate) fn judge_report(
        &mut self,
        server: usize,
        device: usize,
        report: &Report,
        start: u64,
        before: Option<Checksum>,
    ) {
        if report.status != Status::Synced {
            return;
        }
        let format = &self.format;
        let holding = &self.holdings[device];
        let arrived = holding
            .files
            .iter()
            .rev()
            .find(|file| Some(Checksum::of(file)) == report.known.arrived);
        let Some(arrived) = arrived else {
            self.fail(format!(
                "device {device} claims that something else has arrived"
            ));
            return;
        };
        let place = &self.servers[server];
        let was_there = before == report.known.arrived;
        let is_there = place.versions_since(start).any(|version| {
            let Ok(content) = format.read(&version.content) else {
                return false;
            };
            self.contains(arrived, &version.content)
                && (self.contains(&version.content, arrived)
                    || was_there && needs_nothing(&content, &format.read(arrived).unwrap()))
        });
        if !is_there {
            let last = place.versions_since(start).last();
            let last = last.and_then(|version| format.read(&version.content).ok());
            let arrived = format.read(arrived).unwrap();
            let lacks = last.map(|last| [lacks(&last, &arrived), lacks(&arrived, &last)]);
            self.fail(format!(
                "target {server} was never in sync with device {device} ({lacks:?})"
            ));
        }
    }
}
