//! Start page and new database (DB-01, DB-03, DB-04, DB-10).

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use keemesh_service::{
    CreateJob, Credentials, Error, JobControl, Occasion, Session,
    config::{ConfigNotice, Registered},
    file_name as names, read_key_file,
};
use slint::ComponentHandle;

use super::{
    Desk, Handle, Place, connect,
    convert::{self, file_name},
    files::Purpose,
    questions::{FileFacts, Pending, Subject},
    setup_dialog::Goal,
    tab::{Tab, TabId},
    typed_path::new_database_path,
    unlock::UnlockForm,
};
use crate::{
    generated::{
        self, DatabaseRow, FileDialogTexts, MainWindow, Notice, Question, SecretInput, StartPage,
        Topic,
    },
    presenter::{
        invitation,
        problem::{self, PathProblem},
    },
};

/// What has been entered for a new database. The passwords are in the fields
/// for secrets.
#[derive(Default)]
pub(super) struct NewDatabase {
    name: String,
    path: String,
    /// Whether the user has chosen the file. Until then its name follows the
    /// name of the database.
    is_path_chosen: bool,
    key_file: Option<PathBuf>,
    name_problem: &'static str,
    path_problem: PathProblem,
    password_problem: &'static str,
    problem: &'static str,
    job: Option<Arc<JobControl>>,
    /// Everything was locked while the job ran.
    is_locked: bool,
    /// A dialog of the system is open for one of its files.
    is_choosing: bool,
}

impl NewDatabase {
    pub(super) fn is_running(&self) -> bool {
        self.job.is_some()
    }

    /// Whether the user is choosing one of its files in a dialog of the system.
    pub(super) fn set_choosing(&mut self, is_choosing: bool) {
        self.is_choosing = is_choosing;
    }

    /// Whether the job runs and its database will be open afterwards.
    pub(super) fn will_open(&self) -> bool {
        self.job.is_some() && !self.is_locked
    }

    /// The database that is being created is wanted, but nobody is there to
    /// use it.
    pub(super) fn lock_when_created(&mut self) {
        self.is_locked = self.job.is_some();
    }
}

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<StartPage>();
        on_open => |desk, index| desk.open_listed(index);
        on_open_file => |desk| desk.choose_file(Purpose::OpenDatabase);
        on_load_central => |desk| desk.open_central_setup(Goal::Load);
        on_new_database => |desk| desk.start_new_database();
        on_remove => |desk, index| desk.ask_to_remove(index);
    }
    connect! { handle, window.global::<generated::NewDatabase>();
        on_name_edited => |desk, text| desk.name_edited(&text);
        on_path_edited => |desk, text| desk.set_new_path(&text);
        on_choose_path => |desk| desk.choose_file(Purpose::NewDatabase);
        on_choose_key_file => |desk| desk.choose_file(Purpose::KeyFileForNew);
        on_remove_key_file => |desk| desk.new_database.key_file = None;
        on_create => |desk| desk.create_database();
        on_cancel => |desk| desk.cancel_new_database();
    }
}

/// A path as people write it, with `~` for the home folder.
fn shown(path: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    shown_with(home.as_deref(), path)
}

fn shown_with(home: Option<&Path>, path: &Path) -> String {
    let home = home.filter(|home| home.is_absolute());
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        // Joining nothing would leave a separator at the end.
        Some(rest) if rest == Path::new("") => "~".to_owned(),
        Some(rest) => Path::new("~").join(rest).to_string_lossy().into_owned(),
        None => path.to_string_lossy().into_owned(),
    }
}

/// The name of the file for a database with this name. `None` if nothing of the
/// name can be used.
fn as_file_name(name: &str) -> Option<String> {
    // A dot at the start would hide the file.
    names::fitting(name.trim_start_matches(['.', ' ']), names::EXTENSION)
}

impl Desk {
    /// Tells what has happened to the configuration, and makes it permanent.
    pub(super) fn after_opening_the_config(&mut self, notice: ConfigNotice) {
        let topic = match notice {
            ConfigNotice::Fine => return,
            ConfigNotice::BackupUsed { .. } => Topic::ConfigBackupUsed,
            ConfigNotice::Lost { .. } => {
                // Some of the databases can be found again (CFG-04).
                for path in keemesh_service::config::databases_in_data_folder(&self.paths) {
                    self.config.register(Registered {
                        name: path
                            .file_stem()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned(),
                        path,
                        key_file: None,
                    });
                }
                Topic::ConfigLost
            }
            ConfigNotice::Newer => Topic::ConfigNewer,
            ConfigNotice::Unreadable(_) => Topic::ConfigUnreadable,
            // `ConfigNotice` can grow; a new one needs a text of its own.
            _ => return,
        };
        self.notify(
            None,
            Notice {
                topic,
                ..Notice::default()
            },
        );
        if matches!(topic, Topic::ConfigBackupUsed | Topic::ConfigLost) {
            self.save_config();
        }
    }

    /// Writes the configuration in another thread.
    ///
    /// The first write is that of the first use: before that the program has nothing to
    /// remember. So this day is kept with it (UI-60).
    pub(super) fn save_config(&mut self) {
        if let Some(today) = self.today() {
            invitation::note_first_day(&mut self.config, today);
        }
        let job = self.store.save_job(&self.config);
        self.config_jobs += 1;
        self.jobs
            .run(move || job.run(), |desk, result| desk.config_saved(result));
    }

    pub(super) fn config_saved(&mut self, result: Option<keemesh_service::Result<()>>) {
        self.config_jobs = self.config_jobs.saturating_sub(1);
        self.notices
            .retain(|notice| notice.topic != Topic::ConfigNotSaved);
        let code = match result {
            Some(Ok(())) => return,
            // The user has been told at the start.
            Some(Err(Error::NewerConfig)) => return,
            Some(Err(error)) => error.code(),
            None => problem::JOB_LOST,
        };
        let notice = Notice {
            topic: Topic::ConfigNotSaved,
            error: code.into(),
            ..Notice::default()
        };
        self.notify(None, notice);
    }

    /// Opens a tab for a file, or shows the one that it has already.
    pub(super) fn open_database(&mut self, path: PathBuf) {
        let id = self.tab_for(&path);
        let leaving = self.tab(id).and_then(|tab| tab.leaving);
        if leaving == Some(Occasion::Close) {
            // It would go away as soon as its changes are saved.
            self.stay(id);
        }
        self.show_tab(id);
    }

    /// The tab for a file. If there is none, it is made, but not shown.
    pub(super) fn tab_for(&mut self, path: &Path) -> TabId {
        let same = |tab: &&Tab| tab.session.path() == path;
        if let Some(tab) = self.tabs.iter().find(same) {
            return tab.id;
        }
        let known = self
            .config
            .databases
            .iter()
            .find(|known| known.path == path);
        let name = known.map_or_else(
            || {
                path.file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            },
            |known| known.name.clone(),
        );
        let key_file = known.and_then(|known| known.key_file.clone());
        let id = TabId(self.next_tab);
        self.next_tab += 1;
        let unlock = UnlockForm::new(key_file, self.config.rescued(path));
        self.tabs
            .push(Tab::new(id, Session::new(path.to_owned()), name, unlock));
        self.look_at_costs(id);
        id
    }

    fn open_listed(&mut self, index: i32) {
        let listed = convert::place(index).and_then(|index| self.config.databases.get(index));
        if let Some(path) = listed.map(|listed| listed.path.clone()) {
            self.open_database(path);
        }
    }

    fn ask_to_remove(&mut self, index: i32) {
        let listed = convert::place(index).and_then(|index| self.config.databases.get(index));
        if let Some(listed) = listed {
            let subject = Subject::Listed(listed.path.clone());
            let question = if self.missing.contains(&listed.path) {
                Question::RemoveMissingDatabase
            } else {
                Question::RemoveDatabase
            };
            // The list is the only place that knows of such a copy.
            let rescued = self.config.rescued(&listed.path).last();
            let rescued = rescued.map(|copy| copy.path.to_string_lossy().into_owned());
            let file = FileFacts {
                rescued: rescued.unwrap_or_default(),
                ..FileFacts::default()
            };
            let pending = Pending::about(question, subject).named(listed.name.as_str());
            self.ask(pending.with_file(file));
        }
    }

    /// Takes a database out of the list. The file stays (DB-10).
    pub(super) fn remove_from_list(&mut self, path: &Path) {
        self.drop_targets(path, None);
        // The question was about them as well. They would bring it back to the list.
        for copy in self.config.rescued(path).to_vec() {
            self.confirm_rescued(copy.path);
        }
        self.config.remove(path);
        self.save_config();
    }

    /// Whether something in the form for a new database would be missed.
    pub(super) fn has_begun_new_database(&self) -> bool {
        let form = &self.new_database;
        let has_password = [SecretInput::NewPassword, SecretInput::Repetition]
            .iter()
            .any(|input| !self.secrets.is_empty(*input));
        !form.name.is_empty()
            || form.is_path_chosen
            || form.key_file.is_some()
            || form.is_running()
            || form.is_choosing
            || has_password
    }

    fn start_new_database(&mut self) {
        let suggestion = self.window().global::<FileDialogTexts>().get_new_database();
        self.new_database = NewDatabase::default();
        self.name_edited(&suggestion);
        self.new_database.name.clear();
        self.place = Place::NewDatabase;
        self.fill_new_database();
    }

    /// Puts the texts into the fields of the page.
    fn fill_new_database(&self) {
        let window = self.window();
        let page = window.global::<generated::NewDatabase>();
        page.set_name(self.new_database.name.as_str().into());
        page.set_path(self.new_database.path.as_str().into());
    }

    fn name_edited(&mut self, name: &str) {
        name.clone_into(&mut self.new_database.name);
        self.new_database.name_problem = "";
        if !self.new_database.is_path_chosen
            && let Some(file) = as_file_name(name)
        {
            let path = self.new_database_folder().join(file);
            self.new_database.path = path.to_string_lossy().into_owned();
            self.new_database.path_problem = PathProblem::default();
            self.fill_new_database();
        }
    }

    /// Takes the path that the user has typed or chosen.
    pub(super) fn set_new_path(&mut self, path: &str) {
        path.clone_into(&mut self.new_database.path);
        self.new_database.is_path_chosen = true;
        self.new_database.path_problem = PathProblem::default();
        self.fill_new_database();
    }

    /// Where a new database goes if the user does not say otherwise: to the
    /// documents, where it is seen and saved with everything else.
    fn new_database_folder(&self) -> &Path {
        let documents = self.paths.documents.as_deref();
        documents.unwrap_or(&self.paths.data)
    }

    /// The folder and the file name that the dialog suggests.
    pub(super) fn suggested_new_file(&self) -> (PathBuf, String) {
        let path = PathBuf::from(&self.new_database.path);
        let folder = path.parent().filter(|folder| folder.is_absolute());
        (
            folder
                .unwrap_or_else(|| self.new_database_folder())
                .to_owned(),
            file_name(&path),
        )
    }

    pub(super) fn set_key_file_for_new(&mut self, path: PathBuf) {
        self.new_database.key_file = Some(path);
    }

    /// The path of the new database, if everything is there that it needs.
    fn check_new_database(&mut self) -> Option<PathBuf> {
        let form = &mut self.new_database;
        form.name_problem = if form.name.trim().is_empty() {
            problem::NAME_MISSING
        } else if !keemesh_core::xml::can_hold(&form.name) {
            problem::CHARACTERS
        } else {
            ""
        };
        let path = new_database_path(&form.path).and_then(|path| {
            let is_free = path.symlink_metadata().is_err();
            is_free.then_some(path).ok_or(problem::PATH_EXISTS.into())
        });
        let is_empty = self.secrets.is_empty(SecretInput::NewPassword);
        form.password_problem = if !self.secrets.is_repeated() {
            problem::NOT_EQUAL
        } else if is_empty && form.key_file.is_none() {
            problem::NO_KEY
        } else {
            ""
        };
        form.problem = "";
        let is_complete = form.name_problem.is_empty() && form.password_problem.is_empty();
        match path {
            Ok(path) => {
                form.path_problem = PathProblem::default();
                is_complete.then_some(path)
            }
            Err(problem) => {
                form.path_problem = problem;
                None
            }
        }
    }

    fn create_database(&mut self) {
        if self.new_database.job.is_some() {
            return;
        }
        let Some(path) = self.check_new_database() else {
            return;
        };
        let name = self.new_database.name.trim().to_owned();
        let password = self.secrets.take(SecretInput::NewPassword);
        self.secrets.clear();
        // Without a text there is no password at all, only the key file.
        let password = (!password.is_empty()).then_some(password);
        let key_file = self.new_database.key_file.clone();
        let control = Arc::new(JobControl::default());
        self.new_database.job = Some(Arc::clone(&control));

        let registered = Registered {
            name: name.clone(),
            path: path.clone(),
            key_file: key_file.clone(),
        };
        let run = {
            let control = Arc::clone(&control);
            let paths = self.paths.clone();
            move || {
                let key_file = key_file.map(|path| read_key_file(&path)).transpose()?;
                let credentials = Credentials { password, key_file };
                CreateJob {
                    path,
                    name,
                    credentials,
                }
                .run_in(&paths, control.as_ref())
            }
        };
        self.jobs.run(run, move |desk, result| {
            let is_wanted = |job: &Arc<JobControl>| Arc::ptr_eq(job, &control);
            if !desk.new_database.job.as_ref().is_some_and(is_wanted) {
                return;
            }
            desk.new_database.job = None;
            let is_locked = std::mem::take(&mut desk.new_database.is_locked);
            match result {
                Some(Ok(unlocked)) => {
                    // The file is there. If the program ended now, nobody
                    // would find it without the list.
                    desk.config.register(registered.clone());
                    // It is one of KDBX 4. If another program makes an older one of it,
                    // that was not what the user has decided (KDBX-02).
                    desk.config.allow_conversion(&registered.path);
                    desk.save_config();
                    desk.new_database = NewDatabase::default();
                    desk.open_database(registered.path);
                    if let Some(id) = desk.current_tab().filter(|_| !is_locked) {
                        desk.unlocked(id, unlocked, registered.key_file);
                        desk.offer_central(id);
                    }
                }
                Some(Err(Error::Write(std::io::ErrorKind::AlreadyExists))) => {
                    desk.new_database.path_problem = problem::PATH_EXISTS.into();
                }
                Some(Err(error)) => desk.new_database.problem = error.code(),
                None => desk.new_database.problem = problem::JOB_LOST,
            }
        });
    }

    pub(super) fn cancel_new_database(&mut self) {
        // The job deletes nothing if it is too late: the file is on the disk
        // then, and "Load local database" finds it.
        if let Some(job) = self.new_database.job.take() {
            job.cancel();
        }
        self.new_database = NewDatabase::default();
        self.fill_new_database();
        self.place = Place::Start;
    }

    /// Looks which of the listed files are not there. A drive that does not
    /// answer keeps the job waiting and not the window.
    pub(super) fn look_for_files(&mut self) {
        let paths = self
            .config
            .databases
            .iter()
            .map(|listed| listed.path.clone());
        let paths: Vec<PathBuf> = paths.collect();
        self.jobs.run(
            move || paths.into_iter().filter(|path| !path.exists()).collect(),
            |desk, missing| desk.missing = missing.unwrap_or_default(),
        );
    }

    pub(super) fn show_start_page(&self) {
        let rows = self.config.databases.iter().map(|listed| {
            let mut tabs = self.tabs.iter();
            let tab = tabs.find(|tab| tab.session.path() == listed.path && !tab.is_locked());
            DatabaseRow {
                name: listed.name.as_str().into(),
                folder: shown(listed.path.parent().unwrap_or(Path::new(""))).into(),
                path: shown(&listed.path).into(),
                missing: self.missing.contains(&listed.path),
                open: tab.is_some(),
                unsaved: tab.is_some_and(|tab| !tab.session.is_settled()),
            }
        });
        self.lists.databases.set(rows.collect());
    }

    pub(super) fn show_new_database(&self, window: &MainWindow) {
        let page = window.global::<generated::NewDatabase>();
        let form = &self.new_database;
        let key_file = form
            .key_file
            .as_deref()
            .map(Path::to_string_lossy)
            .unwrap_or_default();
        page.set_key_file(key_file.as_ref().into());
        page.set_strength(convert::strength(self.secrets.strength()));
        page.set_busy(form.job.is_some());
        page.set_name_problem(form.name_problem.into());
        page.set_path_problem(form.path_problem.code.into());
        page.set_path_problem_detail(form.path_problem.detail.as_str().into());
        page.set_password_problem(form.password_problem.into());
        page.set_problem(form.problem.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_shown_with_the_separators_of_the_system() {
        let root = std::env::temp_dir();
        let home = root.join("home");
        let file = home.join("Documents").join("Family.kdbx");
        let separator = std::path::MAIN_SEPARATOR;
        let short = format!("~{separator}Documents{separator}Family.kdbx");
        assert_eq!(shown_with(Some(&home), &file), short);
        assert_eq!(shown_with(Some(&home), &home), "~");
        // Another folder that only starts with the same letters.
        let other = root.join("homes").join("Family.kdbx");
        for home in [Some(home.as_path()), Some(Path::new("")), None] {
            assert_eq!(shown_with(home, &other), other.to_str().unwrap());
        }
    }
}
