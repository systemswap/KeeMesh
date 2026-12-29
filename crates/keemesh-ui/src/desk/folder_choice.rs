//! What the page with the folders of a server knows, and what it makes of the
//! answers and of the choice of the user ([`super::server_folders`]).

use keemesh_service::{
    file_name,
    sync::{Expected, ServerBrowser, ServerEntry, ServerFolder, ServerKind, SetupError},
};

use super::setup_dialog::SetupDialog;
use crate::generated::TreeMove;

/// The code of a server that does not say what is in a folder.
const NOT_ALLOWED: &str = "target-not-allowed";

/// A folder that the server was asked for, and its answer.
pub(super) type Answer = (Vec<String>, Result<ServerFolder, SetupError>);

/// The folders of the server, from the first question on.
#[derive(Default)]
pub(super) struct Folders {
    /// The connection. `None` while the server is asked, and after the user has
    /// stopped that.
    pub(super) browser: Option<ServerBrowser>,
    /// The way to the folder that is shown. Each piece is a name of the server.
    pub(super) path: Vec<String>,
    pub(super) shown: ServerFolder,
    /// Why it is not known what is in the folder, or empty.
    pub(super) failure: &'static str,
    /// The row with the keyboard. If it is a file, that one is chosen.
    pub(super) current: Option<usize>,
    /// The folder that is on its way.
    pub(super) asked: Option<Vec<String>>,
    /// The one that the user wants to see instead.
    pub(super) wanted: Option<Vec<String>>,
    /// The name of a file that is to be created.
    pub(super) name: String,
    /// The field for the path is open.
    pub(super) is_open: bool,
    /// What is in that field was typed. It counts then, and not the list.
    pub(super) is_typed: bool,
    /// How many folders were shown. Before the first one there is no page yet.
    pub(super) visits: i32,
}

/// What the user has chosen.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Choice {
    /// The path in the field.
    Typed,
    /// A file in the list.
    Present(String),
    /// A new file in the folder that is shown.
    New(String),
}

impl Folders {
    pub(super) fn is_shown(&self) -> bool {
        self.visits > 0
    }

    pub(super) fn file(&self, row: usize) -> Option<&str> {
        let item = self.shown.items.get(row).filter(|item| !item.is_folder)?;
        Some(&item.name)
    }

    /// The row of the file with this name.
    fn row_of_file(&self, name: &str, kind: ServerKind) -> Option<usize> {
        let mut items = self.shown.items.iter();
        items.position(|item| !item.is_folder && is_same(&item.name, name, kind))
    }

    /// The row of the file that a new one with the name in the field would replace.
    pub(super) fn present_row(&self, kind: ServerKind) -> Option<usize> {
        let name = file_name::with_extension(self.name.as_str().into());
        self.row_of_file(&name.to_string_lossy(), kind)
    }

    fn choice(&self, expected: Expected, path: &str, kind: ServerKind) -> Option<Choice> {
        if self.is_typed {
            return (!path.trim().is_empty()).then_some(Choice::Typed);
        }
        if expected == Expected::Database {
            let name = self.file(self.current?)?;
            return Some(Choice::Present(name.to_owned()));
        }
        if self.name.is_empty() || !self.shown.takes_files {
            return None;
        }
        let present = self.present_row(kind).and_then(|row| self.file(row));
        Some(match present {
            Some(name) => Choice::Present(name.to_owned()),
            None => Choice::New(self.name.clone()),
        })
    }

    /// The path of a file in this folder as the user would type it after the address,
    /// or nothing if it cannot be written so.
    fn path_text(&self, name: &str, entry: &ServerEntry, kind: ServerKind) -> String {
        let address = ServerEntry {
            path: String::new(),
            ..entry.clone()
        };
        // These are in the address already.
        let before = address.folder(kind);
        let mut own = self.path.iter();
        let is_below = before
            .iter()
            .all(|piece| own.next().is_some_and(|own| is_same(own, piece, kind)));
        if name.is_empty() || !is_below || !self.shown.takes_files {
            return String::new();
        }
        let pieces = own.map(String::as_str).chain([name]);
        pieces.collect::<Vec<_>>().join("/")
    }
}

/// Whether both are the same file. A share makes no difference between upper and
/// lower case; other servers are asked.
fn is_same(one: &str, other: &str, kind: ServerKind) -> bool {
    one == other || kind == ServerKind::Smb && one.to_lowercase() == other.to_lowercase()
}

/// The row to which a key leads.
pub(super) fn row_after(
    current: Option<usize>,
    count: usize,
    step: TreeMove,
    page: usize,
) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let row = match (step, current) {
        (TreeMove::Collapse | TreeMove::Expand, current) => return current,
        (TreeMove::End, _) => last,
        (TreeMove::Home, _) | (_, None) => 0,
        (TreeMove::Up, Some(row)) => row.saturating_sub(1),
        (TreeMove::Down, Some(row)) => row.saturating_add(1),
        (TreeMove::PageUp, Some(row)) => row.saturating_sub(page),
        (TreeMove::PageDown, Some(row)) => row.saturating_add(page),
    };
    Some(row.min(last))
}

impl SetupDialog {
    /// What stands for the place where the lists of the server begin: the address,
    /// for a share only the name of the server.
    pub(super) fn name_of_top(&self) -> &str {
        let address = self.typed.address.trim();
        if self.kind != Some(ServerKind::Smb) {
            return address;
        }
        let server = address.split_once("://").map_or(address, |(_, rest)| rest);
        let server = server.trim_start_matches(['/', '\\']);
        server.split(['/', '\\']).next().unwrap_or(server)
    }

    pub(super) fn choice(&self) -> Option<Choice> {
        let folders = self.folders.as_ref()?;
        folders.choice(self.goal.expected(), &self.typed.path, self.kind?)
    }

    /// Whether a file that was to be created is there already. It is used then.
    pub(super) fn uses_present_file(&self) -> bool {
        self.goal.expected() == Expected::Nothing
            && (self.is_present || matches!(self.choice(), Some(Choice::Present(_))))
    }

    /// The user has done something in the list or with the name. The path in the
    /// field follows.
    pub(super) fn follow_choice(&mut self) {
        let entry = self.entry();
        let (Some(folders), Some(kind)) = (&mut self.folders, self.kind) else {
            return;
        };
        folders.is_typed = false;
        let name = if self.goal.expected() == Expected::Nothing {
            let name = file_name::with_extension(folders.name.as_str().into());
            name.to_string_lossy().into_owned()
        } else {
            let chosen = folders.current.and_then(|row| folders.file(row));
            chosen.unwrap_or_default().to_owned()
        };
        self.typed.path = folders.path_text(&name, &entry, kind);
        self.is_present = false;
        self.forget_problem();
    }

    /// Whether going on would take the file in this row.
    pub(super) fn has_chosen(&self, row: usize) -> bool {
        let file = self.folders.as_ref().and_then(|folders| folders.file(row));
        let chosen = self.choice();
        file.is_some_and(|name| chosen == Some(Choice::Present(name.to_owned())))
    }

    /// Puts the keyboard on a row. A file is chosen with it, but the name of a new one
    /// stays until the user takes another.
    pub(super) fn look_at_row(&mut self, row: usize) {
        if self.goal.expected() == Expected::Database {
            return self.go_to_row(row);
        }
        if let Some(folders) = &mut self.folders {
            folders.current = Some(row);
        }
    }

    /// Goes to a row and chooses the file in it.
    pub(super) fn go_to_row(&mut self, row: usize) {
        let creates = self.goal.expected() == Expected::Nothing;
        let Some(folders) = &mut self.folders else {
            return;
        };
        folders.current = Some(row);
        let file = folders.file(row).map(str::to_owned);
        if let Some(name) = file.filter(|_| creates) {
            folders.name = name;
        }
        self.follow_choice();
    }

    /// Shows what the server has answered for the first folder. What was typed
    /// before is chosen again.
    pub(super) fn show_first_folder(&mut self, (path, result): Answer, suggested: String) {
        let entry = self.entry();
        let typed = self.typed.path.trim();
        let (Some(folders), Some(kind)) = (&mut self.folders, self.kind) else {
            return;
        };
        let is_there = path == entry.folder(kind);
        let separates = |c| c == '/' || kind == ServerKind::Smb && c == '\\';
        let name = typed.rsplit(separates).next().unwrap_or_default();
        let has_path = !typed.is_empty();
        folders.name = Some(name.to_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or(suggested);
        folders.take((path, result), kind);
        let row = folders.present_row(kind);
        let creates = self.goal.expected() == Expected::Nothing;
        if has_path && !(is_there && (creates || row.is_some())) {
            // The list does not have it. What was typed is not lost.
            folders.is_open = true;
            folders.is_typed = true;
            return;
        }
        folders.is_open = !folders.failure.is_empty();
        folders.current = row;
        self.follow_choice();
    }

    /// Shows what the server has answered for the folder that the user wanted.
    pub(super) fn show_folder(&mut self, answer: Answer) {
        let creates = self.goal.expected() == Expected::Nothing;
        if let (Some(folders), Some(kind)) = (&mut self.folders, self.kind) {
            let before = std::mem::take(&mut folders.path);
            folders.take(answer, kind);
            // One level up, the keyboard is where the user has come from.
            let from = before.strip_prefix(&*folders.path).unwrap_or_default();
            let mut items = folders.shown.items.iter();
            let row = from
                .first()
                .and_then(|name| items.position(|item| item.is_folder && item.name == *name));
            let present = || folders.present_row(kind).filter(|_| creates);
            folders.current = row.or_else(present);
            // Whoever knows more than the server says can go on.
            folders.is_open |= folders.failure == NOT_ALLOWED;
            self.follow_choice();
        }
    }
}

impl Folders {
    /// What a folder has, or why that is not known. Both are a place to go on from.
    fn take(&mut self, (path, result): Answer, kind: ServerKind) {
        // Files are in the shares, not beside them.
        let takes_files = kind != ServerKind::Smb || !path.is_empty();
        (self.shown, self.failure) = match result {
            Ok(folder) => (folder, ""),
            Err(error) => {
                let folder = ServerFolder {
                    takes_files,
                    ..ServerFolder::default()
                };
                (folder, error.code())
            }
        };
        self.path = path;
        self.current = None;
        self.visits += 1;
    }

    /// The user does not want to wait any more. The folder before stays.
    pub(super) fn stop(&mut self) {
        self.asked = None;
        self.wanted = None;
    }
}

#[cfg(test)]
mod tests {
    use keemesh_service::sync::ServerItem;

    use super::*;
    use crate::{desk::setup_dialog::Goal, generated::SetupStep};

    fn dialog(kind: ServerKind, address: &str, path: &[&str], files: &[&str]) -> SetupDialog {
        let mut dialog = SetupDialog::new(Goal::Load, SetupStep::Folders);
        dialog.kind = Some(kind);
        dialog.typed.address = address.to_owned();
        let items = files.iter().map(|name| ServerItem {
            name: (*name).to_owned(),
            is_folder: false,
        });
        let shown = ServerFolder {
            items: items.collect(),
            has_more: false,
            takes_files: true,
        };
        let mut folders = Folders::default();
        let path = path.iter().map(|name| (*name).to_owned()).collect();
        folders.take((path, Ok(shown)), kind);
        dialog.folders = Some(folders);
        dialog
    }

    /// The path in the field is read after the address, so that both together are
    /// the file.
    #[test]
    fn the_path_of_a_choice_goes_on_where_the_address_ends() {
        for (address, path, text) in [
            ("nas", ["Home", "Keys"], "Home/Keys/a.kdbx"),
            ("smb://nas/home", ["Home", "Keys"], "Keys/a.kdbx"),
            ("\\\\nas\\home\\keys", ["Home", "Keys"], "a.kdbx"),
            // The address leads to another share.
            ("nas/other", ["Home", "Keys"], ""),
        ] {
            let mut dialog = dialog(ServerKind::Smb, address, &path, &["a.kdbx"]);
            assert_eq!(dialog.name_of_top(), "nas");
            dialog.go_to_row(0);
            assert_eq!(dialog.typed.path, text, "{address}");
            let chosen = Some(Choice::Present("a.kdbx".into()));
            assert!(dialog.choice() == chosen && dialog.has_chosen(0));
        }
        let mut dialog = dialog(ServerKind::WebDav, "nas/home", &["home"], &["a.kdbx"]);
        dialog.go_to_row(0);
        assert_eq!(
            (dialog.name_of_top(), &*dialog.typed.path),
            ("nas/home", "home/a.kdbx")
        );
    }

    #[test]
    fn a_share_does_not_tell_upper_from_lower_case() {
        for (kind, row) in [(ServerKind::Smb, Some(0)), (ServerKind::WebDav, None)] {
            let mut dialog = dialog(kind, "nas", &["home"], &["\u{C4}hre.kdbx"]);
            let folders = dialog.folders.as_mut().unwrap();
            folders.name = "\u{E4}hre".into();
            assert_eq!(folders.present_row(kind), row);
        }
    }

    #[test]
    fn keys_stay_in_the_list() {
        use TreeMove::{Collapse, Down, End, Home, PageDown, PageUp, Up};
        for (current, step, row) in [
            (None, Down, 0),
            (None, Up, 0),
            (None, End, 9),
            (Some(0), Up, 0),
            (Some(9), Down, 9),
            (Some(4), Up, 3),
            (Some(4), Down, 5),
            (Some(4), PageUp, 1),
            (Some(4), PageDown, 7),
            (Some(1), PageUp, 0),
            (Some(8), PageDown, 9),
            (Some(4), Home, 0),
            (Some(4), Collapse, 4),
        ] {
            assert_eq!(
                row_after(current, 10, step, 3),
                Some(row),
                "{current:?} {step:?}"
            );
        }
        assert_eq!(row_after(None, 0, Down, 3), None);
    }
}
