//! What comes into an open database from another file (SYNC-06, DB-09).

use std::sync::Arc;

use keemesh_sync::local::{Adopted, Revision};

use super::{Session, conversion::Consent};
use crate::{foreign::Foreign, jobs::Content, sync::MergeResult};

impl Session {
    /// Takes over what another program has written into the own file, see
    /// [`crate::foreign`]. `revision` is the state with which it was merged. A hidden
    /// database gets it as well: its changes still have to reach the file.
    ///
    /// Returns whether the database has something new.
    pub(super) fn take_in(&mut self, foreign: Foreign, revision: u64) -> bool {
        let Foreign {
            version,
            merged,
            exchange,
        } = foreign;
        let Some(open) = &self.open else { return false };
        let file = Arc::clone(&open.file);
        let merged = if revision == self.revision {
            Ok(merged)
        } else {
            // The user has changed something since. This takes a moment, but it comes
            // to an end, and nothing is lost of either side.
            version.merge_into(&open.content)
        };
        // Without a result the file stays as it is, and the next save begins anew.
        let Ok(merged) = merged else { return false };
        let Ok((adopted, old)) = self.take_over(self.revision, merged, true) else {
            return false;
        };
        let Revision(merged) = adopted.revision;
        // The file lacks something of the newest state. All earlier saves lack what
        // was merged, and none of them may take its place.
        let is_behind = adopted.is_target_incomplete;
        let has_file = merged.saturating_sub(u64::from(is_behind));
        let was_needed = self.needs_consent();
        if exchange.accept(&file, has_file, is_behind) && !is_behind {
            self.note_written(merged);
        }
        // Another program has put a file of version 3 in the place of one that could be
        // written. The user has not been asked about that (KDBX-02).
        if self.needs_consent() && !was_needed {
            self.consent = Consent::Awaited;
        }
        if self.is_hidden && self.is_saved() {
            self.close();
        }
        old.is_some()
    }

    /// Puts the result of a merge in the place of the content, if this is still
    /// the state with the number `basis`. Otherwise the result comes back.
    ///
    /// For a merge with the own file, a state of which this file lacks anything gets
    /// a new number even if the content is the old one: it has to be written again,
    /// and a save that began earlier must not do it.
    ///
    /// Also returns the old content, so that it goes away in another thread.
    pub(super) fn take_over(
        &mut self,
        basis: u64,
        merged: MergeResult,
        is_own_file: bool,
    ) -> Result<(Adopted, Option<Content>), Box<MergeResult>> {
        let open = self.open.as_mut();
        let Some(open) = open.filter(|_| self.revision == basis) else {
            return Err(Box::new(merged));
        };
        let needs_file = is_own_file && merged.is_other_incomplete;
        let has_new_number = merged.content.is_some() || needs_file;
        let old = merged
            .content
            .map(|content| std::mem::replace(&mut open.content, content));
        self.revision += u64::from(has_new_number);
        let adopted = Adopted {
            changes: merged.changes,
            log: merged.log,
            is_target_behind: merged.is_other_behind,
            is_target_incomplete: merged.is_other_incomplete,
            revision: Revision(self.revision),
        };
        Ok((adopted, old))
    }
}
