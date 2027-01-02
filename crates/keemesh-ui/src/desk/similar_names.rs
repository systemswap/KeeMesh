//! Points out names that the original takes for the same (KDBX-05).

use keemesh_core::names;

use super::{Desk, tab::TabId};
use crate::{
    generated::{Notice, Topic},
    presenter::shortened::{LINE, beginning},
};

/// More titles than that make the message longer but not clearer.
const NAMED: usize = 3;

impl Desk {
    /// Looks for them after a database was unlocked. The message names the
    /// entries, so it goes when the content does, see `outlives_lock`.
    pub(super) fn point_out_similar_names(&mut self, id: TabId) {
        let Some(tab) = self.tab_mut(id) else { return };
        let remarks = tab.session.remarks();
        // The number also counts what nobody can rename: earlier versions, and
        // the data of other programs.
        if remarks.is_none_or(|remarks| remarks.document.similar_names == 0) {
            return;
        }
        tab.notices
            .retain(|notice| notice.topic != Topic::SimilarNames);
        let Some(database) = tab.session.database() else {
            return;
        };
        // A hint is not worth an error.
        let entries = names::entries_with_similar_names(database).unwrap_or_default();
        if entries.is_empty() {
            return;
        }
        let titles = entries.iter().take(NAMED);
        let titles = titles.filter_map(|entry| Some(database.entry(*entry)?.current.title()));
        let titles = titles.map(|title| beginning(title, LINE));
        let mut shown = titles.collect::<Vec<_>>().join(", ");
        if entries.len() > NAMED {
            shown.push_str(", …");
        }
        tab.notices.push(Notice {
            topic: Topic::SimilarNames,
            first: shown.into(),
            ..Notice::default()
        });
    }

    /// Looks again after a change, as long as the message is there.
    pub(super) fn check_similar_names(&mut self, id: TabId) {
        let is_told = |tab: &super::Tab| {
            let mut notices = tab.notices.iter();
            notices.any(|notice| notice.topic == Topic::SimilarNames)
        };
        if self.tab(id).is_some_and(is_told) {
            self.point_out_similar_names(id);
        }
    }
}
