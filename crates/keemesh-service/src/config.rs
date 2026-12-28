//! The configuration of this device (CFG-01 to CFG-07).

use std::path::PathBuf;

/// Everything that belongs to this device and not to a database.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    /// The settings of the program.
    pub settings: Settings,
    /// The databases on the start page, in their order.
    pub databases: Vec<Registered>,
}

/// The settings of the program (concept: "App (per device)").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// The language of the user interface.
    pub language: Language,
    /// The colours of the user interface.
    pub theme: Theme,
    /// Minutes without activity until everything is locked. `None`: never.
    pub lock_after_minutes: Option<u32>,
    /// Seconds until a copied text disappears from the clipboard.
    pub clear_clipboard_after_seconds: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: Language::Automatic,
            theme: Theme::System,
            lock_after_minutes: Some(5),
            clear_clipboard_after_seconds: 12,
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
