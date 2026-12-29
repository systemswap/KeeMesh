//! The way through the folders of a server to the central file (9.4, step 5).
//!
//! [`ServerBrowser`] is all that the user interface sees. Behind it every protocol
//! has an implementation of [`Browse`]; [`ServerPlace::browse`] chooses it. A new
//! protocol needs nothing else.
//!
//! What a server says is not trusted. A name is shown, and it becomes one piece of
//! a path. It is never read as a path itself, so what could lead out of its folder
//! is left out.

use core::fmt;
use std::path::Path;

use keemesh_core::search::fold;
use keemesh_sync::{
    browse::Browse,
    procedure::looks_temporary,
    target::{Listed, TargetError},
};

use super::{Addresses, server_setup::SetupError};
use crate::JobControl;

/// So many entries of a folder are shown.
const MOST: usize = 1_000;

/// A folder or a database on a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerItem {
    /// The name without the folders before it.
    pub name: String,
    /// Whether it is a folder. The shares of a server are folders as well.
    pub is_folder: bool,
}

/// What the user can choose from in a folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerFolder {
    /// The folders and then the databases, both by name.
    pub items: Vec<ServerItem>,
    /// There are more of them than are shown here.
    pub has_more: bool,
    /// Whether a new file can be here. That is not so where the server only has its
    /// shares.
    pub takes_files: bool,
}

/// A place at which the folders of a user can begin.
pub(super) struct Start {
    /// All addresses of the server, with a file right in this place. It need not
    /// exist.
    pub(super) addresses: Addresses,
    pub(super) server: Box<dyn Browse>,
}

/// The folders of a server for a setup that has begun. `Debug` shows nothing of it.
///
/// All of it belongs to one login. After the first refusal nothing more is sent
/// (NET-24).
pub struct ServerBrowser {
    /// The places that are still possible, the preferred one first.
    starts: Vec<Start>,
    /// Whether it is certain that the first one is the right one. Nextcloud and
    /// ownCloud have to be asked (NET-18).
    is_certain: bool,
}

impl ServerBrowser {
    pub(super) fn new(starts: Vec<Start>, is_certain: bool) -> Self {
        Self { starts, is_certain }
    }

    /// The addresses at which the folders begin.
    pub(super) fn addresses(&self) -> Option<&Addresses> {
        self.starts.first().map(|start| &start.addresses)
    }

    /// Whether the right place is known.
    pub(super) fn is_certain(&self) -> bool {
        self.is_certain
    }

    /// The first folder that the user sees: this one if it is there, otherwise the
    /// top. Returns its path as well.
    ///
    /// Needs a thread of its own.
    ///
    /// # Errors
    ///
    /// Those of [`ServerBrowser::list`] for the top.
    pub fn begin(
        &mut self,
        path: Vec<String>,
        control: &JobControl,
    ) -> Result<(Vec<String>, ServerFolder), SetupError> {
        if !path.is_empty() {
            match self.list(&path, control) {
                Ok(folder) => return Ok((path, folder)),
                Err(error) if ends_the_way(&error) => return Err(error),
                Err(_) => {}
            }
        }
        Ok((Vec::new(), self.list(&[], control)?))
    }

    /// What is in a folder. Every piece of the path is a name that was in the list
    /// of the folder before it. Without any piece it is the top.
    ///
    /// Needs a thread of its own.
    ///
    /// # Errors
    ///
    /// * [`SetupError::NoUserFolder`],
    /// * [`SetupError::Server`]. If it does not [end the way](ends_the_way), other
    ///   folders can still be asked for.
    pub fn list(
        &mut self,
        path: &[String],
        control: &JobControl,
    ) -> Result<ServerFolder, SetupError> {
        if !self.is_certain {
            self.find_start(control)?;
        }
        let start = self.starts.first_mut().ok_or(TargetError::Refused)?;
        let takes_files = !(path.is_empty() && matches!(start.addresses, Addresses::Smb(_)));
        let items = start.server.list(path, control)?;
        Ok(to_show(items, takes_files))
    }

    /// Finds the first place that is there. The next one is tried only after an
    /// answer that says that this one is missing.
    fn find_start(&mut self, control: &JobControl) -> Result<(), SetupError> {
        while let Some(start) = self.starts.first_mut() {
            match start.server.list(&[], control) {
                Ok(_) => {
                    self.is_certain = true;
                    self.starts.truncate(1);
                    return Ok(());
                }
                // The last one stays: another attempt begins with it.
                Err(TargetError::NoFolder) if self.starts.len() > 1 => {
                    self.starts.remove(0);
                }
                Err(TargetError::NoFolder) => break,
                Err(error) => return Err(error.into()),
            }
        }
        Err(SetupError::NoUserFolder)
    }
}

impl fmt::Debug for ServerBrowser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerBrowser").finish_non_exhaustive()
    }
}

/// Whether an error is about the server or the login and not about a folder. The
/// user has to correct the address, the name or the password then, or try again
/// later.
#[must_use]
pub fn ends_the_way(error: &SetupError) -> bool {
    match error {
        SetupError::Server(error) => matches!(
            error,
            TargetError::NotReachable
                | TargetError::Busy(_)
                | TargetError::SignInRefused
                | TargetError::Certificate
                | TargetError::Unprotected
                | TargetError::Cancelled
        ),
        SetupError::NoUserFolder => true,
        SetupError::Exists | SetupError::Missing | SetupError::Database(_) => false,
    }
}

/// Chooses what is of use, and brings it into order.
fn to_show(items: Vec<Listed>, takes_files: bool) -> ServerFolder {
    let items = items.into_iter().filter(is_of_use);
    let mut items: Vec<ServerItem> = items
        .map(|item| ServerItem {
            name: item.name,
            is_folder: item.is_folder,
        })
        .collect();
    items.sort_by_cached_key(|item| {
        // The same order as everywhere in the program. Without memory for it, the
        // name itself has to do.
        let folded = fold(&item.name).map(|text| text.expose().to_vec());
        (
            !item.is_folder,
            folded.unwrap_or_default(),
            item.name.clone(),
        )
    });
    let has_more = items.len() > MOST;
    items.truncate(MOST);
    ServerFolder {
        items,
        has_more,
        takes_files,
    }
}

fn is_of_use(item: &Listed) -> bool {
    let extension = Path::new(&item.name).extension();
    let is_database = extension.is_some_and(|it| it.eq_ignore_ascii_case("kdbx"));
    is_one_name(&item.name) && (item.is_folder || is_database && !looks_temporary(&item.name))
}

/// Whether a name can be shown as it is and stands for exactly one piece of a path.
fn is_one_name(name: &str) -> bool {
    // With these a name looks like another one.
    let turns_text = |c| matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    !matches!(name, "" | "." | "..")
        && !name.contains(['/', '\\', char::REPLACEMENT_CHARACTER])
        && !name.contains(char::is_control)
        && !name.contains(turns_text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str, is_folder: bool) -> Listed {
        Listed {
            name: name.to_owned(),
            is_folder,
            size: None,
            modified: None,
        }
    }

    fn names(folder: &ServerFolder) -> Vec<&str> {
        folder.items.iter().map(|item| &*item.name).collect()
    }

    #[test]
    fn folders_come_first_and_everything_is_in_order() {
        let items = [
            ("b.kdbx", false),
            ("Zoo", true),
            ("Ähre", true),
            ("A.KDBX", false),
            ("notes.txt", false),
            ("beta", true),
            ("kdbx", false),
            (".hidden", true),
            ("picture.kdbx.png", false),
        ];
        let items = items.map(|(name, is_folder)| item(name, is_folder)).into();
        let folder = to_show(items, true);
        let expected = [".hidden", "Ähre", "beta", "Zoo", "A.KDBX", "b.kdbx"];
        assert_eq!(names(&folder), expected);
        assert!(!folder.has_more && folder.takes_files);
        assert_eq!(folder.items.iter().filter(|it| it.is_folder).count(), 4);
    }

    #[test]
    fn a_name_that_could_be_more_than_one_is_left_out() {
        for name in [
            "",
            ".",
            "..",
            "a/b",
            "/etc",
            "a\\b",
            "..\\..",
            "a\nb",
            "a\0",
            "a\u{7F}",
            "a\u{85}",
            "a\u{FFFD}",
            "a\u{202E}xbdk.exe",
            "a\u{2066}",
        ] {
            for is_folder in [true, false] {
                let name = if is_folder {
                    name.to_owned()
                } else {
                    format!("{name}.kdbx")
                };
                // With the extension these are names like others.
                if matches!(&*name, ".kdbx" | "..kdbx" | "...kdbx") {
                    continue;
                }
                let folder = to_show(vec![item(&name, is_folder)], true);
                assert_eq!(names(&folder), [""; 0], "{name:?}");
            }
        }
        let strange = "a b%2F..%5C&'\"?*:|<>é日本語..x";
        let folder = to_show(vec![item(strange, true)], true);
        assert_eq!(names(&folder), [strange]);
    }

    #[test]
    fn a_file_that_a_sync_has_left_is_no_database() {
        let name = keemesh_sync::procedure::temporary_name("Family.kdbx", true).unwrap();
        let folder = to_show(vec![item(&name, false), item("Family.kdbx", false)], true);
        assert_eq!(names(&folder), ["Family.kdbx"]);
    }

    #[test]
    fn only_the_first_ones_of_very_many() {
        let many = |count: usize| {
            let items = (0..count)
                .rev()
                .map(|number| item(&format!("{number:05}"), true));
            to_show(items.collect(), true)
        };
        let folder = many(MOST);
        assert!(folder.items.len() == MOST && !folder.has_more);
        let folder = many(MOST + 1);
        assert!(folder.items.len() == MOST && folder.has_more);
        assert_eq!(folder.items[MOST - 1].name, "00999");
    }
}
