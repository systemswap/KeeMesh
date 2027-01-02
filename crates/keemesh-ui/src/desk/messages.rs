//! Messages that nobody may have read: about a save before the tab was closed or the
//! program has ended (DB-09), and about changes that an automatic lock could only
//! rescue into a copy (SEC-03).
//!
//! The configuration keeps them. They are shown in the tab of their database, and on
//! the start page if it is in no tab, until the user closes them.

use std::path::{Path, PathBuf};

use keemesh_service::{
    ConfirmRescueJob, FindRescuedJob, FoundRescue,
    config::{Message, MessageKind, RescueCopy},
};

use super::{Desk, convert::file_name, tab::TabId};
use crate::generated::{Notice, Page, Topic};

/// A message in the configuration.
struct Kept {
    /// The file of its database.
    path: PathBuf,
    about: About,
}

enum About {
    Save(Message),
    Rescued(RescueCopy),
}

impl Kept {
    fn notice(&self) -> Notice {
        let (topic, first, second) = match &self.about {
            About::Save(message) => {
                let topic = match message.kind {
                    MessageKind::SavedBeside => Topic::SavedBeside,
                    MessageKind::Merged => Topic::Merged,
                    MessageKind::Recreated => Topic::Recreated,
                };
                (topic, file_name(&message.file), file_name(&self.path))
            }
            About::Rescued(copy) => {
                let shown = copy.path.to_string_lossy().into_owned();
                (Topic::Rescued, shown.clone(), shown)
            }
        };
        Notice {
            topic,
            first: first.into(),
            second: second.into(),
            ..Notice::default()
        }
    }
}

impl Desk {
    /// Keeps a message about a save of a database until the user has closed it. `file`
    /// is the one in which the database was before that save.
    pub(super) fn keep_message(&mut self, id: TabId, kind: MessageKind, file: &Path) {
        let Some(tab) = self.tab(id) else { return };
        let path = tab.session.path().to_owned();
        let file = file.to_owned();
        self.config.note_message(&path, Message { kind, file });
        self.save_config();
    }

    /// Whether the user has not closed yet a message of this kind.
    pub(super) fn keeps_message(&self, path: &Path, kind: MessageKind) -> bool {
        let mut messages = self.config.messages(path).iter();
        messages.any(|message| message.kind == kind)
    }

    /// The messages in the configuration for what the window shows now.
    fn kept_messages(&self) -> Vec<Kept> {
        if let Some(tab) = self.noticed_tab().and_then(|id| self.tab(id)) {
            let path = tab.session.path();
            // The page of a locked database says itself that there is a copy.
            let copies = self.rescued_of(path).filter(|_| tab.has_content());
            return self.messages_of(path).chain(copies).collect();
        }
        if self.page() != Page::Start {
            return Vec::new();
        }
        let in_tab = |path: &Path| self.tabs.iter().any(|tab| tab.session.path() == path);
        let listed = self.config.databases.iter();
        let alone = listed
            .map(|database| &*database.path)
            .filter(|path| !in_tab(path));
        alone
            .flat_map(|path| self.messages_of(path).chain(self.rescued_of(path)))
            .collect()
    }

    fn messages_of<'a>(&'a self, path: &'a Path) -> impl Iterator<Item = Kept> + 'a {
        let messages = self.config.messages(path).iter();
        messages.map(|message| Kept {
            path: path.to_owned(),
            about: About::Save(message.clone()),
        })
    }

    fn rescued_of<'a>(&'a self, path: &'a Path) -> impl Iterator<Item = Kept> + 'a {
        let copies = self.config.rescued(path).iter();
        copies.map(|copy| Kept {
            path: path.to_owned(),
            about: About::Rescued(copy.clone()),
        })
    }

    pub(super) fn kept_notices(&self) -> Vec<Notice> {
        self.kept_messages().iter().map(Kept::notice).collect()
    }

    /// The user has closed a message. Returns whether it was one of these.
    pub(super) fn confirm_kept(&mut self, notice: &Notice) -> bool {
        let mut messages = self.kept_messages().into_iter();
        let Some(kept) = messages.find(|kept| kept.notice() == *notice) else {
            return false;
        };
        match &kept.about {
            About::Save(message) => self.config.confirm_message(&kept.path, message),
            About::Rescued(copy) => {
                self.config.forget_rescue(&kept.path, &copy.path);
                self.confirm_rescued(copy.path.clone());
            }
        }
        self.save_config();
        true
    }

    /// The user knows of a rescued copy. It stays where it is, and the next start does
    /// not find it once more.
    pub(super) fn confirm_rescued(&mut self, copy: PathBuf) {
        let job = ConfirmRescueJob::new(&self.paths, copy);
        // The end of the program waits for it, as for the configuration.
        self.config_jobs += 1;
        self.jobs.run(
            move || job.run(),
            |desk, _| desk.config_jobs = desk.config_jobs.saturating_sub(1),
        );
    }

    /// Looks for rescued copies. The configuration does not know of one that was
    /// rescued when it could not be written.
    pub(super) fn look_for_rescued(&mut self) {
        let job = FindRescuedJob::new(&self.paths);
        self.jobs.run(
            move || job.run(),
            |desk, found| desk.rescued_found(found.unwrap_or_default()),
        );
    }

    fn rescued_found(&mut self, found: Vec<FoundRescue>) {
        let mut has_news = false;
        for found in found {
            let (database, copy) = (found.database.clone(), found.copy.path.clone());
            if !self.config.note_found_rescue(found) {
                continue;
            }
            has_news = true;
            // The one that was opened together with the program.
            let mut tabs = self.tabs.iter_mut();
            if let Some(tab) = tabs.find(|tab| tab.session.path() == database) {
                tab.unlock.show_rescued(&copy, String::new());
            }
        }
        if has_news {
            self.save_config();
            self.look_for_files();
        }
    }
}
