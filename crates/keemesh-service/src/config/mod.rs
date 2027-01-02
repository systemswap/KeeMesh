//! The configuration of this device (CFG-01 to CFG-07).
//!
//! [`ConfigStore`] reads and writes it. Nothing in it is secret: of a key file
//! it knows the place and never the content, and of a database nothing that
//! stands in it.

mod document;
mod merge;
mod messages;
mod moved;
mod store;
mod target_document;
mod targets;
#[cfg(test)]
mod tests;

use std::{
    collections::{BTreeMap, BTreeSet},
    ops::RangeInclusive,
    path::{Path, PathBuf},
    time::SystemTime,
};

use keemesh_core::{generator, model::Uuid};

use crate::{finding::Finding, rescue::FoundRescue};

pub(crate) use document::{Field, Object};
pub use messages::{Message, MessageKind};
pub(crate) use moved::FormerFile;
pub use store::{ConfigJob, ConfigNotice, ConfigStore, databases_in_data_folder};
pub use targets::{PENDING_AT_MOST, Target, is_overdue};

/// Everything that belongs to this device and not to a database.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    /// The settings of the program.
    pub settings: Settings,
    /// Whether the user has confirmed what everybody is told before the first
    /// use (UI-56).
    pub knows_first_note: bool,
    /// The day on which the program was used for the first time on this device
    /// (UI-60).
    pub first_day: Option<DayText>,
    /// The first day on which the program may ask for support by itself again
    /// (UI-60). `None`: it has not asked yet.
    pub no_invitation_before: Option<DayText>,
    /// The databases on the start page, in their order.
    pub databases: Vec<Registered>,
    /// The window as the user has left it.
    pub window: Window,
    /// The last settings of the password generator (UI-51).
    pub generator: generator::Settings,
    /// What is remembered of each database on the start page. The rest is not
    /// written.
    pub(crate) notes: BTreeMap<PathBuf, Notes>,
}

/// A day as it stands in the configuration, such as `2027-12-31`.
///
/// What is no day is kept as it was found. Whoever decides something by it has to
/// know that there was something that cannot be read: that is not the same as
/// nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayText(pub String);

/// The settings of the program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// The language of the user interface.
    pub language: Language,
    /// The colours of the user interface.
    pub theme: Theme,
    /// The key of the colour scheme (UI-40a). The user interface has the list of
    /// them and decides what a key means that it does not know.
    pub colour_scheme: String,
    /// The arrangement of the user interface.
    pub layout: Layout,
    /// Minutes without activity until everything is locked. `None`: never.
    /// The possible values are [`Settings::LOCK_AFTER_MINUTES`].
    pub lock_after_minutes: Option<u32>,
    /// Whether everything is locked at once when the screen is locked, before
    /// standby and when another user comes to the screen (SEC-02), see
    /// [`crate::Occasion::of`].
    pub lock_with_screen: bool,
    /// Seconds until a copied text disappears from the clipboard. The possible
    /// values are [`Settings::CLEAR_CLIPBOARD_AFTER_SECONDS`].
    pub clear_clipboard_after_seconds: u32,
    /// Whether every change is saved at once (DB-08a), see
    /// [`crate::next_step`].
    pub save_automatically: bool,
    /// By how many pixels texts are larger than usual, and icons and rows with
    /// them (UI-05a). The possible values are [`Settings::TEXT_SIZE_OFFSET`].
    pub text_size_offset: i32,
    /// Whether lines in the tree show what belongs to a group (UI-15).
    pub tree_lines: bool,
    /// Whether the tree shows the entries below their groups. Otherwise only the
    /// list has them. The compact layout has no such list, so its tree always
    /// shows them (UI-15, UI-20).
    pub tree_entries: bool,
    /// Whether the tree is sorted by title. Otherwise it has the order of the
    /// file, which the user can change (UI-15).
    pub sort_tree_by_title: bool,
}

impl Settings {
    /// The range of [`Settings::lock_after_minutes`] (SEC-01).
    pub const LOCK_AFTER_MINUTES: RangeInclusive<u32> = 1..=120;
    /// The range of [`Settings::clear_clipboard_after_seconds`] (SEC-10).
    pub const CLEAR_CLIPBOARD_AFTER_SECONDS: RangeInclusive<u32> = 5..=120;
    /// The range of [`Settings::text_size_offset`] (UI-05a).
    pub const TEXT_SIZE_OFFSET: RangeInclusive<i32> = -2..=6;
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: Language::Automatic,
            theme: Theme::System,
            colour_scheme: "sunny-glade".to_owned(),
            layout: Layout::Automatic,
            lock_after_minutes: Some(5),
            lock_with_screen: true,
            clear_clipboard_after_seconds: 12,
            save_automatically: true,
            text_size_offset: 0,
            tree_lines: true,
            tree_entries: true,
            sort_tree_by_title: false,
        }
    }
}

/// The language of the user interface (I18N-05).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Language {
    Automatic,
    German,
    English,
}

/// The colours of the user interface (UI-41).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Theme {
    System,
    Light,
    Dark,
}

/// The arrangement of the user interface (UI-02).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// The size of the window decides.
    Automatic,
    /// One page after the other, as on a phone.
    Compact,
    /// The tree beside the list, as on a desk, wherever there is room.
    Wide,
}

/// The window and the dividers in it (UI-11), in logical pixels. `None`: the
/// user has not changed it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Window {
    /// The width of the window.
    pub width: Option<u32>,
    /// The height of the window.
    pub height: Option<u32>,
    /// The width of the group tree.
    pub tree_width: Option<u32>,
    /// The height of the entry list.
    pub list_height: Option<u32>,
}

/// A database on the start page (DB-01).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registered {
    /// The name that is shown.
    pub name: String,
    /// The file.
    pub path: PathBuf,
    /// The key file that was used last.
    pub key_file: Option<PathBuf>,
}

/// A state of a database that could not be saved in its own file and was
/// written into the data folder instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RescueCopy {
    /// The file.
    pub path: PathBuf,
    /// When it was written, to the second.
    pub time: SystemTime,
}

/// What the device remembers of a database.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Notes {
    pub(crate) expanded: Option<BTreeSet<Uuid>>,
    pub(crate) rescued: Vec<RescueCopy>,
    /// See [`Config::messages`].
    messages: Vec<Message>,
    /// See [`Config::note_finding`].
    finding: Option<Finding>,
    targets: Vec<Target>,
    /// See [`Config::pending_since`].
    pending_since: Option<SystemTime>,
    /// See [`Config::formers`].
    former: Vec<FormerFile>,
    /// See [`Config::allows_conversion`].
    may_convert: bool,
}

impl Config {
    /// Puts a database at the end of the list, or changes the one with the
    /// same file in its place.
    pub fn register(&mut self, database: Registered) {
        match self.find(&database.path) {
            Some(found) => *found = database,
            None => self.databases.push(database),
        }
    }

    /// Puts the file in which a session goes on behind the one from which it
    /// came, see [`crate::SaveReport::SavedBeside`]. The list then shows both
    /// states, and the older one is not opened by mistake.
    ///
    /// The name is the one of the file, because both databases have the same
    /// one. The sync targets are those of the original.
    pub fn register_beside(&mut self, original: &Path, beside: &Path) {
        if self.find(beside).is_some() {
            return;
        }
        let place = self.databases.iter().position(|db| db.path == original);
        let key_file = place
            .and_then(|place| self.databases.get(place))
            .and_then(|original| original.key_file.clone());
        let name = beside.file_stem().unwrap_or_default();
        let database = Registered {
            name: name.to_string_lossy().into_owned(),
            path: beside.to_owned(),
            key_file,
        };
        let place = place.map_or(self.databases.len(), |place| place + 1);
        self.databases.insert(place, database);
        if let Some(notes) = self.notes.get(original).map(Notes::for_file_beside) {
            self.notes.insert(beside.to_owned(), notes);
        }
    }

    /// Takes a database out of the list and forgets what was remembered of it.
    /// The file stays (DB-10).
    pub fn remove(&mut self, path: &Path) {
        self.databases.retain(|database| database.path != path);
        self.notes.remove(path);
    }

    /// The groups that the user has expanded in the tree on this device
    /// (UI-15). `None` if the database was never open here: then the state
    /// from the file is the first one.
    #[must_use]
    pub fn expanded_groups(&self, path: &Path) -> Option<&BTreeSet<Uuid>> {
        self.notes.get(path)?.expanded.as_ref()
    }

    /// Remembers all groups that are expanded. This is not a change to the
    /// database.
    pub fn set_expanded_groups(&mut self, path: &Path, groups: BTreeSet<Uuid>) {
        self.notes_of(path).expanded = Some(groups);
    }

    /// Whether the file of a database may be written as version 4 although it is one of
    /// version 3 (KDBX-02). Nothing is known of a database that an earlier version of the
    /// program has registered, so the user is asked.
    ///
    /// This is about the file on this device. What may be done with a file at a
    /// target is known of [each target](Target::allows_conversion).
    #[must_use]
    pub fn allows_conversion(&self, path: &Path) -> bool {
        self.notes.get(path).is_some_and(|notes| notes.may_convert)
    }

    /// Remembers that the user has agreed to version 4, or that the database was
    /// created in it by this program. This stays although the file is of version 4 by
    /// then: an older file can come back to its place, from a backup or from another
    /// device, and the user has answered already.
    pub fn allow_conversion(&mut self, path: &Path) {
        self.notes_of(path).may_convert = true;
    }

    /// The states of a database that were rescued and not looked after yet.
    /// The user is told about them when the database is unlocked.
    #[must_use]
    pub fn rescued(&self, path: &Path) -> &[RescueCopy] {
        self.notes.get(path).map_or(&[], |notes| &notes.rescued)
    }

    /// Remembers a rescued state, see [`crate::Session::rescue_job`]. This is
    /// written before the database is locked. Where that fails, the next start finds
    /// the file by the note beside it, see [`crate::FindRescuedJob`].
    ///
    /// Only what belongs to a database on the start page is written, so this
    /// one is put there if it is missing.
    pub fn note_rescue(&mut self, path: &Path, rescued: &crate::Rescued) {
        self.register_if_missing(path);
        self.notes_of(path).rescued.push(RescueCopy {
            path: rescued.path().to_owned(),
            time: rescued.time(),
        });
    }

    /// Remembers a rescued state that was found at the start. Returns whether it was
    /// not known yet.
    pub fn note_found_rescue(&mut self, found: FoundRescue) -> bool {
        // The database can have moved since, and so can what is known of it.
        let mut known = self.notes.values().flat_map(|notes| &notes.rescued);
        if known.any(|copy| copy.path == found.copy.path) {
            return false;
        }
        self.register_if_missing(&found.database);
        self.notes_of(&found.database).rescued.push(found.copy);
        true
    }

    /// Forgets a rescued state when the user has looked after it, see
    /// [`crate::ConfirmRescueJob`] for the note beside it. The file stays.
    pub fn forget_rescue(&mut self, path: &Path, copy: &Path) {
        if let Some(notes) = self.notes.get_mut(path) {
            notes.rescued.retain(|rescued| rescued.path != copy);
        }
    }

    /// What was found in the file of a database when it was opened. Returns whether the
    /// user has to be told: that is once, and once more only when there is something
    /// else or more of it.
    pub fn note_finding(&mut self, path: &Path, finding: Option<Finding>) -> bool {
        if finding.is_none() && !self.notes.contains_key(path) {
            return false;
        }
        let told = std::mem::replace(&mut self.notes_of(path).finding, finding);
        finding.is_some_and(|finding| finding.is_news_after(told))
    }

    /// Puts a database on the start page that is not there, with the name of its file.
    fn register_if_missing(&mut self, path: &Path) {
        if self.find(path).is_none() {
            let name = path.file_stem().unwrap_or_default();
            self.register(Registered {
                name: name.to_string_lossy().into_owned(),
                path: path.to_owned(),
                key_file: None,
            });
        }
    }

    fn find(&mut self, path: &Path) -> Option<&mut Registered> {
        self.databases
            .iter_mut()
            .find(|database| database.path == path)
    }

    fn notes_of(&mut self, path: &Path) -> &mut Notes {
        self.notes.entry(path.to_owned()).or_default()
    }
}
