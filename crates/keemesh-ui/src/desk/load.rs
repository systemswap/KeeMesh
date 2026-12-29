//! "Load central database": a database that other devices use already gets a
//! working copy on this one (DB-05).

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use keemesh_service::{
    Central, Error, LoadJob, LookAtCentralJob,
    config::Registered,
    suggested_copy,
    sync::{CheckedPlace, TargetPlace},
};
use slint::ComponentHandle;

use super::{
    Desk, Handle, central_setup::Login, connect, convert::file_name, dialogs::OpenDialog,
    files::Purpose, typed_path::new_database_path,
};
use crate::{
    generated::{self, MainWindow},
    presenter::problem::{self, PathProblem},
};

/// What has been chosen so far.
#[derive(Default)]
pub(super) struct LoadDialog {
    central: Option<Central>,
    /// For a central file on a server.
    login: Option<Login>,
    /// Where the working copy is to be.
    path: String,
    path_problem: PathProblem,
    problem: &'static str,
    /// The job that runs. Its result counts only for the same dialog.
    job: Option<Arc<()>>,
}

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<generated::LoadCentral>();
        on_edited => |desk, path| desk.set_working_copy(&path);
        on_choose_path => |desk| desk.choose_file(Purpose::WorkingCopy);
        on_load => |desk| desk.load_central();
        on_cancel => |desk| desk.close_dialog();
    }
}

impl Desk {
    fn load_dialog(&mut self) -> Option<&mut LoadDialog> {
        match &mut self.open_dialog {
            OpenDialog::LoadCentral(dialog) => Some(dialog),
            _ => None,
        }
    }

    /// The dialog that waits for this job. Another one may be open by now.
    fn load_dialog_for(&mut self, job: &Arc<()>) -> Option<&mut LoadDialog> {
        let dialog = self.load_dialog()?;
        let is_same = dialog.job.as_ref().is_some_and(|own| Arc::ptr_eq(own, job));
        is_same.then(|| {
            dialog.job = None;
            dialog
        })
    }

    /// The user has chosen a central file. If a database of this device has it
    /// already, that one is shown: a second working copy would only confuse.
    pub(super) fn chosen_central_to_load(&mut self, central: PathBuf) {
        self.load_from(Central::File(central), None);
    }

    /// The same for a central file on a server, with the login for it.
    pub(super) fn load_from(&mut self, central: Central, login: Option<Login>) {
        let place = match &central {
            Central::File(path) => TargetPlace::LocalPath(path.clone()),
            Central::Server(setup) => TargetPlace::Server(setup.place().clone()),
        };
        let mut known = self.config.databases.iter();
        let has_it = |known: &&Registered| {
            let mut targets = self.config.targets(&known.path).iter();
            targets.any(|target| target.place().is_same_file(&place))
                && !self.missing.contains(&known.path)
        };
        if let Some(path) = known.find(has_it).map(|known| known.path.clone()) {
            self.open_database(path);
            return;
        }
        let token = Arc::new(());
        self.open_dialog = OpenDialog::LoadCentral(LoadDialog {
            central: Some(central.clone()),
            login,
            job: Some(Arc::clone(&token)),
            ..LoadDialog::default()
        });
        self.fill_working_copy("");
        let folder = self.paths.data.clone();
        self.jobs.run(
            move || match central {
                Central::File(central) => LookAtCentralJob { central, folder }.run(),
                // The setup has looked at it already.
                Central::Server(setup) => Ok(suggested_copy(&setup, &folder)),
            },
            move |desk, result| {
                let Some(dialog) = desk.load_dialog_for(&token) else {
                    return;
                };
                match result {
                    Some(Ok(path)) => {
                        let path = path.to_string_lossy().into_owned();
                        dialog.path.clone_from(&path);
                        desk.fill_working_copy(&path);
                    }
                    Some(Err(error)) => dialog.problem = error.code(),
                    None => dialog.problem = problem::JOB_LOST,
                }
            },
        );
    }

    /// Puts the path into the field of the dialog.
    fn fill_working_copy(&self, path: &str) {
        let window = self.window();
        window
            .global::<generated::LoadCentral>()
            .set_path(path.into());
    }

    /// Takes the place that the user has typed.
    fn set_working_copy(&mut self, path: &str) {
        if let Some(dialog) = self.load_dialog() {
            path.clone_into(&mut dialog.path);
            dialog.path_problem = PathProblem::default();
        }
    }

    /// Takes the place that the user has chosen.
    pub(super) fn chosen_working_copy(&mut self, path: &Path) {
        let path = path.to_string_lossy();
        self.set_working_copy(&path);
        self.fill_working_copy(&path);
    }

    /// The folder and the name that the dialog of the system suggests.
    pub(super) fn suggested_working_copy(&self) -> (Option<PathBuf>, Option<String>) {
        let OpenDialog::LoadCentral(dialog) = &self.open_dialog else {
            return (None, None);
        };
        let path = Path::new(&dialog.path);
        let folder = path.parent().filter(|folder| folder.is_absolute());
        (folder.map(Path::to_owned), Some(file_name(path)))
    }

    fn load_central(&mut self) {
        let paths = self.paths.clone();
        let Some(dialog) = self.load_dialog().filter(|dialog| dialog.job.is_none()) else {
            return;
        };
        dialog.problem = "";
        let path = match new_database_path(&dialog.path) {
            Ok(path) => path,
            Err(problem) => {
                dialog.path_problem = problem;
                return;
            }
        };
        dialog.path_problem = PathProblem::default();
        let Some(central) = dialog.central.clone() else {
            return;
        };
        let token = Arc::new(());
        dialog.job = Some(Arc::clone(&token));
        let job = LoadJob {
            central,
            working_copy: path.clone(),
        };
        self.jobs.run(
            move || job.run_in(&paths),
            move |desk, result| {
                // The user may have closed the dialog. The new file stays then,
                // like every file that this program has written completely.
                let Some(dialog) = desk.load_dialog_for(&token) else {
                    return;
                };
                match result {
                    Some(Ok(checked)) => {
                        let login = dialog.login.take();
                        desk.loaded(path, checked, login);
                    }
                    Some(Err(error @ (Error::Write(_) | Error::IsWorkingCopy))) => {
                        dialog.path_problem = error.code().into();
                    }
                    Some(Err(error)) => dialog.problem = error.code(),
                    None => dialog.problem = problem::JOB_LOST,
                }
            },
        );
    }

    /// The working copy is there. The first unlocking syncs it.
    fn loaded(&mut self, path: PathBuf, checked: CheckedPlace, login: Option<Login>) {
        let name = path.file_stem().unwrap_or_default();
        self.config.register(Registered {
            name: name.to_string_lossy().into_owned(),
            path: path.clone(),
            key_file: None,
        });
        let result = self.config.add_checked_target(&path, checked);
        if let (Ok(target), Some(login)) = (&result, login) {
            self.take_login(&path, *target, login);
        }
        self.save_config();
        self.open_dialog = OpenDialog::None;
        self.open_database(path);
        let Some(id) = self.current_tab() else { return };
        match result {
            Ok(_) => self.point_out_central_name(id),
            Err(error) => self.report_problem(Some(id), error.code()),
        }
    }

    pub(super) fn show_load_dialog(&self, window: &MainWindow) {
        let OpenDialog::LoadCentral(dialog) = &self.open_dialog else {
            return;
        };
        let page = window.global::<generated::LoadCentral>();
        let central = match &dialog.central {
            Some(Central::File(path)) => path.to_string_lossy().into_owned(),
            Some(Central::Server(setup)) => setup.place().shown(),
            None => String::new(),
        };
        page.set_central(central.into());
        page.set_busy(dialog.job.is_some());
        page.set_path_problem(dialog.path_problem.code.into());
        page.set_path_problem_detail(dialog.path_problem.detail.as_str().into());
        page.set_problem(dialog.problem.into());
    }

    #[allow(clippy::unused_self)]
    pub(super) fn clear_load_dialog(&self, window: &MainWindow) {
        let page = window.global::<generated::LoadCentral>();
        page.set_central("".into());
        page.set_path("".into());
        page.set_problem("".into());
        page.set_path_problem("".into());
        page.set_path_problem_detail("".into());
    }
}
