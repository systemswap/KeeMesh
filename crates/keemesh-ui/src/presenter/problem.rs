//! Codes of problems that arise in the user interface itself. The codes of
//! the core and of the service are used as they are.

use keemesh_service::file_name::NameProblem;

/// What is wrong with a path that was typed or chosen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PathProblem {
    /// Empty if nothing is wrong.
    pub(crate) code: &'static str,
    /// What the text for the code has to name, such as characters of the file name.
    pub(crate) detail: String,
}

impl From<&'static str> for PathProblem {
    fn from(code: &'static str) -> Self {
        Self {
            code,
            detail: String::new(),
        }
    }
}

impl From<NameProblem> for PathProblem {
    fn from(problem: NameProblem) -> Self {
        Self {
            code: problem.code(),
            detail: problem.detail(),
        }
    }
}

/// The date cannot be read.
pub(crate) const DATE: &str = "date";
/// A name is empty.
pub(crate) const NAME_MISSING: &str = "name-missing";
/// A name is there already.
pub(crate) const NAME_REPEATED: &str = "edit-repeated-name";
/// Other programs take a name for one that is there already.
pub(crate) const NAME_SIMILAR: &str = "edit-similar-name";
/// There is a character that a database cannot store.
pub(crate) const CHARACTERS: &str = "edit-characters";
/// No path was entered.
pub(crate) const PATH_MISSING: &str = "path-missing";
/// The path does not begin with the topmost folder.
pub(crate) const PATH_RELATIVE: &str = "path-relative";
/// There is a file already.
pub(crate) const PATH_EXISTS: &str = "write-exists";
/// There is a file already, and a copy does not replace it.
pub(crate) const COPY_EXISTS: &str = "copy-exists";
/// The file has too many bytes for an attachment.
pub(crate) const ATTACHMENT_TOO_LARGE: &str = "attachment-too-large";
/// Files were chosen, but the database was locked before they were read.
pub(crate) const FILES_NOT_ADDED: &str = "files-not-added";
/// The repeated password is another one.
pub(crate) const NOT_EQUAL: &str = "not-equal";
/// The master password or the key file is missing.
pub(crate) const NO_KEY: &str = "no-key";
/// The clipboard cannot be used.
pub(crate) const CLIPBOARD: &str = "clipboard";
/// The browser cannot be opened.
pub(crate) const BROWSER: &str = "browser";
/// The database is open and so its file is not deleted.
pub(crate) const STILL_OPEN: &str = "still-open";
/// A job has ended without an answer.
pub(crate) const JOB_LOST: &str = "job-lost";
