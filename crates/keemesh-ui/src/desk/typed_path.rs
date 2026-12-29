//! The dialog in which the user types the path of a file: where the system has no
//! dialog for files, and where a name from there is to be corrected (DB-11).

use std::path::{Path, PathBuf};

use keemesh_service::{Error, file_name as names};
use slint::ComponentHandle;

use super::{
    Desk, Handle, Place, connect,
    dialogs::OpenDialog,
    files::Purpose,
    tab::{Tab, TabId},
};
use crate::{
    generated::{FileDialogTexts, MainWindow, PathDialog},
    presenter::problem::{self, PathProblem},
};

/// The place for a path that the user types, because the system has no dialog
/// for files or because the name from there is not possible on every device.
pub(super) struct PathRequest {
    purpose: Purpose,
    tab: Option<TabId>,
    /// Whether the user has chosen a name already and is to correct it.
    is_correction: bool,
    problem: PathProblem,
}

impl PathRequest {
    /// The database that was shown when the file was asked for.
    pub(super) fn tab(&self) -> Option<TabId> {
        self.tab
    }
}

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<PathDialog>();
        on_accept => |desk| desk.accept_path();
        on_cancel => |desk| desk.cancel_path();
    }
}

/// The path of a new database that the user has typed, or what is wrong with it.
/// The extension is added if there is none.
pub(super) fn new_database_path(text: &str) -> Result<PathBuf, PathProblem> {
    let path = names::with_extension(whole_path(text)?);
    names::check(&path)?;
    Ok(path)
}

fn whole_path(text: &str) -> Result<PathBuf, PathProblem> {
    let path = PathBuf::from(text.trim());
    if path.as_os_str().is_empty() {
        Err(problem::PATH_MISSING.into())
    } else if path.is_relative() {
        Err(problem::PATH_RELATIVE.into())
    } else {
        Ok(path)
    }
}

impl Desk {
    /// The system has no dialog for files.
    pub(super) fn ask_for_path(&mut self, purpose: Purpose, tab: Option<TabId>) {
        let (folder, name) = self.suggested_file(&purpose);
        let path = name
            .map(|name| folder.unwrap_or_default().join(name))
            .unwrap_or_default();
        self.open_path_dialog(
            &path,
            PathRequest {
                purpose,
                tab,
                is_correction: false,
                problem: PathProblem::default(),
            },
        );
    }

    fn open_path_dialog(&mut self, path: &Path, request: PathRequest) {
        let window = self.window();
        window
            .global::<PathDialog>()
            .set_path(path.to_string_lossy().as_ref().into());
        self.path_request = Some(request);
    }

    /// The user has chosen a name for a new database that is not possible on every
    /// device. They correct it themselves: the program never changes a name that
    /// somebody has chosen (DB-11).
    pub(super) fn ask_for_another_name(
        &mut self,
        purpose: &Purpose,
        tab: Option<TabId>,
        path: &Path,
        problem: PathProblem,
    ) {
        if self.is_wanted(purpose, tab) {
            let request = PathRequest {
                purpose: purpose.clone(),
                tab,
                is_correction: true,
                problem,
            };
            self.open_path_dialog(path, request);
        } else if *purpose == Purpose::Copy {
            // Whoever has chosen a file expects it to be there.
            self.report_problem(tab, Error::Locked.code());
        }
    }

    /// Whether the place is still there for which a new database was chosen. The
    /// user may have left it, or locked the database, while the dialog of the
    /// system was open.
    fn is_wanted(&self, purpose: &Purpose, tab: Option<TabId>) -> bool {
        let tab = tab.and_then(|id| self.tab(id));
        match purpose {
            Purpose::NewDatabase => self.place == Place::NewDatabase,
            Purpose::WorkingCopy => matches!(self.open_dialog, OpenDialog::LoadCentral(_)),
            // This works for a hidden database as well.
            Purpose::Copy => tab.is_some_and(|tab| !tab.is_locked()),
            _ => tab.is_some_and(Tab::has_content),
        }
    }

    fn accept_path(&mut self) {
        let text = self.window().global::<PathDialog>().get_path();
        let Some(request) = &mut self.path_request else {
            return;
        };
        let path = if request.purpose.creates_database() {
            new_database_path(&text)
        } else {
            whole_path(&text)
        };
        // Here nobody has asked whether the file may be replaced.
        let path = path.and_then(|path| match request.purpose {
            _ if !request.purpose.is_saving() || path.symlink_metadata().is_err() => Ok(path),
            Purpose::Copy => Err(problem::COPY_EXISTS.into()),
            _ => Err(problem::PATH_EXISTS.into()),
        });
        let path = match path {
            Ok(path) => path,
            Err(problem) => {
                request.problem = problem;
                return;
            }
        };
        let (purpose, tab) = (request.purpose.clone(), request.tab);
        self.path_request = None;
        let _ = self.chosen(&purpose, tab, vec![path]);
    }

    pub(super) fn cancel_path(&mut self) {
        if let Some(request) = self.path_request.take() {
            self.not_chosen(&request.purpose, request.tab);
        }
    }

    pub(super) fn show_path_request(&self, window: &MainWindow) {
        let page = window.global::<PathDialog>();
        let Some(request) = &self.path_request else {
            if page.get_open() {
                // It can hold the name of an attachment.
                page.set_path("".into());
                page.set_problem("".into());
                page.set_problem_detail("".into());
                page.set_open(false);
            }
            return;
        };
        let texts = window.global::<FileDialogTexts>();
        page.set_title(texts.invoke_title(request.purpose.text()));
        page.set_saving(request.purpose.is_saving());
        page.set_correcting(request.is_correction);
        page.set_problem(request.problem.code.into());
        page.set_problem_detail(request.problem.detail.as_str().into());
        page.set_open(true);
    }
}
