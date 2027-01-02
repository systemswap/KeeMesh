//! Messages about saves that nobody may have read: the tab was closed, or the program
//! has ended (DB-09).
//!
//! The configuration keeps them. They are shown in the tab of their database, and on
//! the start page if it is in no tab, until the user closes them.

use std::path::{Path, PathBuf};

use keemesh_service::config::{Message, MessageKind};

use super::{Desk, convert::file_name, tab::TabId};
use crate::generated::{Notice, Page, Topic};

/// A message in the configuration.
struct Kept {
    /// The file of its database.
    path: PathBuf,
    message: Message,
}

impl Kept {
    fn notice(&self) -> Notice {
        Notice {
            topic: match self.message.kind {
                MessageKind::SavedBeside => Topic::SavedBeside,
                MessageKind::Merged => Topic::Merged,
                MessageKind::Recreated => Topic::Recreated,
            },
            first: file_name(&self.message.file).into(),
            second: file_name(&self.path).into(),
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
            return self.messages_of(tab.session.path()).collect();
        }
        if self.page() != Page::Start {
            return Vec::new();
        }
        let in_tab = |path: &Path| self.tabs.iter().any(|tab| tab.session.path() == path);
        let listed = self.config.databases.iter();
        let paths = listed.map(|database| &*database.path);
        let alone = paths.filter(|path| !in_tab(path));
        alone.flat_map(|path| self.messages_of(path)).collect()
    }

    fn messages_of<'a>(&'a self, path: &'a Path) -> impl Iterator<Item = Kept> + 'a {
        let messages = self.config.messages(path).iter().cloned();
        messages.map(|message| Kept {
            path: path.to_owned(),
            message,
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
        self.config.confirm_message(&kept.path, &kept.message);
        self.save_config();
        true
    }
}
