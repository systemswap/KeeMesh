//! What a save has done besides saving, until the user has confirmed it (DB-09).
//!
//! The last save of a database can be the one before its tab is closed or the
//! program ends. Nobody reads a message then, so it is remembered together with the
//! database.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{
    Config,
    document::{Field, Object},
};

/// Something that the user has to hear of a save.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// What has happened.
    pub kind: MessageKind,
    /// The file as the user knows it. For [`MessageKind::SavedBeside`] this is the
    /// one from which the database came, and the database has another one now.
    pub file: PathBuf,
}

/// What a save has done, see [`crate::SaveReport`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageKind {
    /// The database goes on in another file.
    SavedBeside,
    /// What another program has written was merged.
    Merged,
    /// The file was gone and was written again.
    Recreated,
}

impl Config {
    /// Remembers a message about a save of the database in `path` until
    /// [`Config::confirm_message`]. An earlier one of the same kind is replaced: it
    /// says less than the new one.
    ///
    /// Only what belongs to a database on the start page is written, so this one is
    /// put there if it is missing.
    pub fn note_message(&mut self, path: &Path, message: Message) {
        self.register_if_missing(path);
        let messages = &mut self.notes_of(path).messages;
        messages.retain(|noted| noted.kind != message.kind);
        messages.push(message);
    }

    /// The messages about saves of a database that the user has not confirmed yet.
    #[must_use]
    pub fn messages(&self, path: &Path) -> &[Message] {
        self.notes.get(path).map_or(&[], |notes| &notes.messages)
    }

    /// The user knows it now.
    pub fn confirm_message(&mut self, path: &Path, message: &Message) {
        if let Some(notes) = self.notes.get_mut(path) {
            notes.messages.retain(|noted| noted != message);
        }
    }
}

impl MessageKind {
    const ALL: [Self; 3] = [Self::SavedBeside, Self::Merged, Self::Recreated];

    fn name(self) -> &'static str {
        match self {
            Self::SavedBeside => "saved-beside",
            Self::Merged => "merged",
            Self::Recreated => "recreated",
        }
    }
}

impl Field for Message {
    fn read(value: &Value) -> Option<Self> {
        let name = value.get("kind")?.as_str()?;
        let mut kinds = MessageKind::ALL.into_iter();
        Some(Self {
            kind: kinds.find(|kind| kind.name() == name)?,
            file: PathBuf::read(value.get("file")?)?,
        })
    }

    fn write(&self) -> Value {
        Value::Object(Object::from_iter([
            ("kind".to_owned(), self.kind.name().into()),
            ("file".to_owned(), PathBuf::write(&self.file)),
        ]))
    }
}
