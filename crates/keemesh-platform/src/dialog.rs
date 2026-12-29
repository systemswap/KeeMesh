//! The dialogs of the system for choosing a file.

use std::{io, path::PathBuf};

/// Which files a dialog shows. All texts are for the user and come
/// translated from the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFilter {
    /// The name of the filter.
    pub name: String,
    /// Patterns such as `*.kdbx`. The dialog of the system decides whether
    /// upper case and lower case are the same.
    pub patterns: Vec<String>,
}

/// What a dialog shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DialogRequest {
    /// The title.
    pub title: String,
    /// The filters; the first one is selected at the beginning. Without any,
    /// the dialog shows all files.
    pub filters: Vec<FileFilter>,
    /// The folder at the beginning.
    pub folder: Option<PathBuf>,
    /// The suggested name. Only for saving.
    pub file_name: Option<String>,
}

/// The dialogs of the system for choosing a file.
///
/// Every function waits until the user has decided, so it is called in a
/// thread of its own.
pub trait FileDialog: Send + Sync {
    /// Lets the user choose an existing file. `None` if the user has
    /// cancelled.
    ///
    /// # Errors
    ///
    /// There is no dialog, or it ended without an answer.
    fn open_file(&self, request: &DialogRequest) -> io::Result<Option<PathBuf>>;

    /// Lets the user choose existing files, as many as they like. None if the
    /// user has cancelled.
    ///
    /// # Errors
    ///
    /// As with [`FileDialog::open_file`]. If one of the files is not on this
    /// computer, that is an error as well: nobody would learn that it was left
    /// out.
    fn open_files(&self, request: &DialogRequest) -> io::Result<Vec<PathBuf>>;

    /// Lets the user choose where a file is to be saved. `None` if the user
    /// has cancelled.
    ///
    /// The file may exist: some dialogs ask whether it may be replaced, and
    /// the answer says nothing about what the program does.
    ///
    /// # Errors
    ///
    /// As with [`FileDialog::open_file`].
    fn save_file(&self, request: &DialogRequest) -> io::Result<Option<PathBuf>>;
}

/// The dialogs of the system.
#[must_use]
pub fn system_file_dialog() -> Box<dyn FileDialog> {
    #[cfg(target_os = "linux")]
    return Box::new(crate::linux::Portal::default());
    #[cfg(windows)]
    return Box::new(crate::windows::SystemDialog);
    #[cfg(not(any(target_os = "linux", windows)))]
    Box::new(NoDialog)
}

/// Stands in on a platform without an implementation.
#[cfg(not(any(target_os = "linux", windows)))]
struct NoDialog;

#[cfg(not(any(target_os = "linux", windows)))]
impl FileDialog for NoDialog {
    fn open_file(&self, _: &DialogRequest) -> io::Result<Option<PathBuf>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn open_files(&self, _: &DialogRequest) -> io::Result<Vec<PathBuf>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn save_file(&self, _: &DialogRequest) -> io::Result<Option<PathBuf>> {
        Err(io::ErrorKind::Unsupported.into())
    }
}
