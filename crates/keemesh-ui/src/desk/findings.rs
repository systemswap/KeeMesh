//! Points out that there is something in a file that the user does not see (KDBX-04).

use keemesh_service::{Finding, FindingKind};

use super::{Desk, tab::TabId};
use crate::generated::{Notice, Topic};

impl Desk {
    /// Looks after a database was unlocked. The user is told once of a file and what is
    /// in it, so the message stays when the database is locked: perhaps it was not read
    /// yet. It says nothing about the content.
    pub(super) fn point_out_finding(&mut self, id: TabId) {
        let Some(tab) = self.tab(id) else { return };
        let finding = tab.session.remarks().and_then(Finding::of);
        let path = tab.session.path().to_owned();
        if !self.config.note_finding(&path, finding) {
            return;
        }
        self.save_config();
        let topic = match finding.map(|finding| finding.kind) {
            Some(FindingKind::Unknown) => Topic::UnknownContent,
            Some(FindingKind::Damaged) => Topic::DamagedContent,
            Some(FindingKind::Unplaced) => Topic::UnplacedContent,
            None => return,
        };
        let notice = Notice {
            topic,
            ..Notice::default()
        };
        self.notify(Some(id), notice);
    }
}
