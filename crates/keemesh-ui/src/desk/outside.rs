//! What another program has written into the file of an open database (DB-09).
//!
//! A save finds it, and so does a look at the file when the user comes back to the
//! window. `keemesh-service` merges it; here the result goes onto the screen.

use std::time::Duration;

use keemesh_core::model::Time;
use keemesh_platform::Moment;
use keemesh_service::{Error, FileState, Occasion, Saved, TakeInJob, config::MessageKind};

use super::{Desk, convert::file_name, tab::TabId};
use crate::generated::{Notice, Topic};

/// How long a look at the file on the disk counts.
const LOOK_AGAIN_AFTER: Duration = Duration::from_secs(10);

/// What a look at the file has brought.
enum Seen {
    /// Nothing that the database does not have, or nobody knows.
    Nothing,
    /// The database can take over what another program has written.
    News(Box<Saved>),
    /// It cannot be merged.
    Unusable,
}

impl Seen {
    fn of(result: keemesh_service::Result<Option<Saved>>) -> Self {
        match result {
            Ok(Some(saved)) => Self::News(Box::new(saved)),
            Err(Error::Changed) => Self::Unusable,
            _ => Self::Nothing,
        }
    }
}

impl Desk {
    /// Looks whether another program has changed the file. Whoever comes back to the
    /// window moves the mouse first, so this is the moment in which it comes to the
    /// foreground.
    pub(super) fn look_at_file(&mut self, now: Moment) {
        let Some(id) = self.usable_tab() else { return };
        let Some(tab) = self.tab(id) else { return };
        let looked_at = tab.view.looked_at;
        if looked_at.is_none_or(|at| now.since(at) >= LOOK_AGAIN_AFTER) {
            self.look(id);
        }
    }

    /// Looks at the file now, and takes over what another program has written.
    pub(super) fn look(&mut self, id: TabId) {
        let now = self.now();
        let Some(tab) = self.tab_mut(id) else { return };
        // A sync looks itself, and it writes the file. Moving it looks as well.
        let is_moving = tab.relocation.moving.is_some();
        if is_moving || tab.saving.is_running() || tab.session.is_syncing() {
            return;
        }
        tab.view.looked_at = Some(now);
        let Some(look) = tab.session.look_job() else {
            return;
        };
        // `None` for a database whose content is perhaps wrong.
        let take_in = tab.session.take_in_job();
        self.jobs.run(
            move || match look.run() {
                Ok(FileState::Changed) => {
                    take_in.map_or(Seen::Unusable, |job: TakeInJob| Seen::of(job.run()))
                }
                _ => Seen::Nothing,
            },
            move |desk, seen| desk.seen(id, seen.unwrap_or(Seen::Nothing)),
        );
    }

    fn seen(&mut self, id: TabId, seen: Seen) {
        let Some(tab) = self.tab_mut(id) else { return };
        // A save or a sync that has begun in the meantime looks itself, and a database
        // on its way to another place is copied as it is. Nothing is lost: the file
        // stays as it is, and the next one who looks finds the same.
        let is_writing = tab.saving.is_under_way() || tab.session.is_syncing();
        if !tab.has_content() || is_writing || tab.relocation.moving.is_some() {
            return;
        }
        match seen {
            Seen::Nothing => {}
            Seen::News(saved) => {
                let report = tab.session.saved(*saved);
                self.report_save(id, report);
                self.note_save(id);
                // What the file lacks is a change like every other one.
                self.save_if_due(id, Occasion::Change);
            }
            Seen::Unusable => {
                let notice = Notice {
                    topic: Topic::ChangedOutside,
                    ..Notice::default()
                };
                self.notify(Some(id), notice);
            }
        }
    }

    /// Another program has changed the file, and the database has merged that.
    pub(super) fn report_merge(&mut self, id: TabId, has_news: bool) {
        self.merged(id, has_news);
        let Some(tab) = self.tab_mut(id).filter(|_| has_news) else {
            return;
        };
        let path = tab.session.path().to_owned();
        // Once is enough, however often that happens.
        tab.notices.retain(|notice| notice.topic != Topic::Merged);
        let is_seen = tab.has_content() && tab.leaving.is_none();
        if !is_seen {
            // Perhaps nobody looks before the next start.
            self.keep_message(id, MessageKind::Merged, &path);
        } else if !self.keeps_message(&path, MessageKind::Merged) {
            let notice = Notice {
                topic: Topic::Merged,
                first: file_name(&path).into(),
                ..Notice::default()
            };
            self.notify(Some(id), notice);
        }
    }

    /// The content comes from a merge. What is being entered in an editor stays as it
    /// is.
    pub(super) fn merged(&mut self, id: TabId, is_changed: bool) {
        let Some(tab) = self.tab_mut(id) else { return };
        if tab.session.is_settled() {
            tab.unsaved_since = None;
        } else if tab.unsaved_since.is_none() {
            tab.unsaved_since = Some(Time::now());
        }
        // A hidden database shows nothing.
        if is_changed && tab.has_content() {
            self.check_similar_names(id);
            self.refresh(id);
        }
    }
}
