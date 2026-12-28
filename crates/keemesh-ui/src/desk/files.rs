//! Choosing files, and what is done with them.

use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

use keemesh_core::{kdbx::Attachment, model::Time, secret::SecretBytes};
use keemesh_platform::{DialogRequest, FileFilter};
use keemesh_service::{Error, ExportJob, sync::Expected};
use slint::ComponentHandle;

use super::{Desk, Handle, connect, convert::file_name, icon_files::Goal, tab::TabId};
use crate::{
    generated::{FileDialogTexts, FilePurpose, MainWindow, Notice, PathDialog, Topic},
    presenter::{
        date::{self, DateForm},
        problem,
    },
};

/// Larger files are no attachments. The whole database has to fit into the
/// memory several times when it is saved.
const LARGEST_ATTACHMENT: u64 = 256 << 20;

/// The pictures that can become icons (ICON-11). For some dialogs, upper case
/// and lower case are different.
const PICTURES: [&str; 6] = ["*.png", "*.jpg", "*.jpeg", "*.PNG", "*.JPG", "*.JPEG"];

/// What a file is chosen for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Purpose {
    OpenDatabase,
    NewDatabase,
    KeyFile,
    KeyFileForNew,
    /// A copy of the database that is shown.
    Copy,
    /// The database that several devices keep in sync.
    CentralFile,
    /// A place where the first sync creates it.
    NewCentralFile,
    /// A central file for which this device gets a working copy.
    CentralToLoad,
    /// The place of that working copy.
    WorkingCopy,
    /// Another place for the file of the database that is shown.
    NewPlace,
    /// For the entry in the editor.
    AddAttachment,
    /// An attachment, see `Tab::outgoing`.
    SaveAttachment {
        number: u64,
        name: String,
    },
    /// Pictures that become icons.
    Icons(Goal),
}

/// The place for a path that the user types, because the system has no dialog
/// for files.
pub(super) struct PathRequest {
    purpose: Purpose,
    tab: Option<TabId>,
    problem: &'static str,
}

impl PathRequest {
    /// The database that was shown when the file was asked for.
    pub(super) fn tab(&self) -> Option<TabId> {
        self.tab
    }
}

impl Purpose {
    fn text(&self) -> FilePurpose {
        match self {
            Self::OpenDatabase => FilePurpose::OpenDatabase,
            Self::NewDatabase => FilePurpose::NewDatabase,
            Self::KeyFile | Self::KeyFileForNew => FilePurpose::KeyFile,
            Self::Copy => FilePurpose::DatabaseCopy,
            Self::CentralFile | Self::CentralToLoad => FilePurpose::CentralFile,
            Self::WorkingCopy => FilePurpose::WorkingCopy,
            Self::NewCentralFile => FilePurpose::NewCentralFile,
            Self::NewPlace => FilePurpose::NewPlace,
            Self::AddAttachment => FilePurpose::Attachment,
            Self::SaveAttachment { .. } => FilePurpose::SaveAttachment,
            Self::Icons(goal) if goal.takes_several() => FilePurpose::Icons,
            Self::Icons(_) => FilePurpose::IconPicture,
        }
    }

    fn takes_several(&self) -> bool {
        matches!(self, Self::Icons(goal) if goal.takes_several())
    }

    /// Whether a new file is written.
    fn is_saving(&self) -> bool {
        matches!(
            self,
            Self::NewDatabase
                | Self::Copy
                | Self::NewCentralFile
                | Self::WorkingCopy
                | Self::NewPlace
                | Self::SaveAttachment { .. }
        )
    }

    fn is_database(&self) -> bool {
        matches!(
            self,
            Self::OpenDatabase
                | Self::NewDatabase
                | Self::Copy
                | Self::CentralFile
                | Self::NewCentralFile
                | Self::CentralToLoad
                | Self::WorkingCopy
                | Self::NewPlace
        )
    }
}

pub(super) fn connect(window: &MainWindow, handle: &Handle) {
    connect! { handle, window.global::<PathDialog>();
        on_accept => |desk| desk.accept_path();
        on_cancel => |desk| desk.cancel_path();
    }
}

/// Reads a file with at most `limit` bytes. `None` if it has more; then
/// nothing of it was read.
fn read_file(path: &Path, limit: u64) -> io::Result<Option<SecretBytes>> {
    // Opening something like a pipe would wait until somebody writes into it.
    let metadata = fs::metadata(path)?;
    if metadata.is_dir() {
        return Err(io::ErrorKind::IsADirectory.into());
    }
    if !metadata.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    if metadata.len() > limit {
        return Ok(None);
    }
    let file = fs::File::open(path)?;
    let size = usize::try_from(metadata.len()).unwrap_or(0);
    let mut content = SecretBytes::with_capacity(size)
        .map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))?;
    // It can grow while it is read.
    let read = io::copy(&mut file.take(limit + 1), &mut content)?;
    Ok((read <= limit).then_some(content))
}

/// Reads a file that the user has chosen. `too_large` is the code for one that
/// has more than `limit` bytes.
pub(super) fn read_chosen(
    path: &Path,
    limit: u64,
    too_large: &'static str,
) -> Result<SecretBytes, &'static str> {
    match read_file(path, limit) {
        Ok(Some(content)) => Ok(content),
        Ok(None) => Err(too_large),
        Err(error) => Err(Error::Read(error.kind()).code()),
    }
}

impl Desk {
    /// Shows the dialog of the system and waits for it in another thread.
    pub(super) fn choose_file(&mut self, purpose: Purpose) {
        let request = self.dialog_request(&purpose);
        let dialog = self.dialog.clone();
        let (is_saving, takes_several) = (purpose.is_saving(), purpose.takes_several());
        let tab = match &purpose {
            Purpose::Icons(goal) => Some(goal.tab()),
            _ => self.noticed_tab(),
        };
        self.jobs.run(
            move || {
                if is_saving {
                    Ok(Vec::from_iter(dialog.save_file(&request)?))
                } else if takes_several {
                    dialog.open_files(&request)
                } else {
                    Ok(Vec::from_iter(dialog.open_file(&request)?))
                }
            },
            move |desk, result: Option<io::Result<Vec<PathBuf>>>| match result {
                Some(Ok(paths)) if paths.is_empty() => desk.not_chosen(&purpose, tab),
                Some(Ok(paths)) => {
                    // The user may have locked the database in the meantime.
                    let _ = desk.chosen(&purpose, tab, paths);
                }
                // There is no dialog: the user types the path.
                Some(Err(_)) | None => desk.ask_for_path(purpose, tab),
            },
        );
    }

    fn dialog_request(&self, purpose: &Purpose) -> DialogRequest {
        let window = self.window();
        let texts = window.global::<FileDialogTexts>();
        let all = FileFilter {
            name: texts.get_all_files().into(),
            patterns: vec!["*".to_owned()],
        };
        let mut filters = vec![all];
        if purpose.is_database() {
            let databases = FileFilter {
                name: texts.get_databases().into(),
                patterns: vec!["*.kdbx".to_owned()],
            };
            filters.insert(0, databases);
        }
        if matches!(purpose, Purpose::Icons(_)) {
            let pictures = FileFilter {
                name: texts.get_pictures().into(),
                patterns: PICTURES.map(str::to_owned).to_vec(),
            };
            filters.insert(0, pictures);
        }
        let (folder, file_name) = self.suggested_file(purpose);
        DialogRequest {
            title: texts.invoke_title(purpose.text()).into(),
            filters,
            folder,
            file_name,
        }
    }

    /// The folder and the name that a dialog suggests.
    fn suggested_file(&self, purpose: &Purpose) -> (Option<PathBuf>, Option<String>) {
        let tab = self.noticed_tab().and_then(|id| self.tab(id));
        let folder = tab
            .and_then(|tab| tab.session.path().parent())
            .map(Path::to_owned);
        match purpose {
            Purpose::NewDatabase => {
                let (folder, name) = self.suggested_new_file();
                (Some(folder), Some(name))
            }
            Purpose::Copy => {
                let path = tab.map(|tab| tab.session.path()).unwrap_or(Path::new(""));
                let stem = path.file_stem().unwrap_or_default().to_string_lossy();
                // With the time, so that one copy after the other gets a name of
                // its own. A colon is not possible in every file system.
                let now = Time::now();
                let form = DateForm::International;
                let time = date::moment_text(now, form, self.local_time.as_ref());
                let time = time.replace(':', "-");
                (folder, Some(format!("{stem} {time}.kdbx")))
            }
            // Not the folder: this file belongs to another one.
            Purpose::NewCentralFile => (None, tab.map(|tab| file_name(tab.session.path()))),
            Purpose::NewPlace => (folder, tab.map(|tab| file_name(tab.session.path()))),
            Purpose::WorkingCopy => self.suggested_working_copy(),
            Purpose::SaveAttachment { name, .. } => {
                // The name comes from the file: it must not lead anywhere.
                (None, Some(file_name(Path::new(name))))
            }
            _ => (None, None),
        }
    }

    fn ask_for_path(&mut self, purpose: Purpose, tab: Option<TabId>) {
        let (folder, name) = self.suggested_file(&purpose);
        let path = name
            .map(|name| folder.unwrap_or_default().join(name))
            .unwrap_or_default();
        let window = self.window();
        window
            .global::<PathDialog>()
            .set_path(path.to_string_lossy().as_ref().into());
        self.path_request = Some(PathRequest {
            purpose,
            tab,
            problem: "",
        });
    }

    fn accept_path(&mut self) {
        let text = self.window().global::<PathDialog>().get_path();
        let path = PathBuf::from(text.trim());
        let Some(request) = &mut self.path_request else {
            return;
        };
        request.problem = if path.as_os_str().is_empty() {
            problem::PATH_MISSING
        } else if path.is_relative() {
            problem::PATH_RELATIVE
        } else if request.purpose.is_saving() && path.symlink_metadata().is_ok() {
            // Here nobody has asked whether the file may be replaced.
            match request.purpose {
                Purpose::Copy => problem::COPY_EXISTS,
                _ => problem::PATH_EXISTS,
            }
        } else {
            ""
        };
        if !request.problem.is_empty() {
            return;
        }
        let (purpose, tab) = (request.purpose.clone(), request.tab);
        self.path_request = None;
        let _ = self.chosen(&purpose, tab, vec![path]);
    }

    /// Does what the file was chosen for. `None` if that is not possible any
    /// more, for example because the database was locked.
    fn chosen(&mut self, purpose: &Purpose, tab: Option<TabId>, paths: Vec<PathBuf>) -> Option<()> {
        let mut paths = paths.into_iter();
        match purpose {
            Purpose::OpenDatabase => self.open_database(paths.next()?),
            Purpose::NewDatabase => self.set_new_path(&paths.next()?.to_string_lossy()),
            Purpose::KeyFileForNew => self.set_key_file_for_new(paths.next()?),
            Purpose::KeyFile => {
                let path = paths.next();
                self.tab_mut(tab?)?.unlock.set_key_file(path);
            }
            Purpose::Copy => self.write_copy(tab?, paths.next()?),
            Purpose::CentralFile => self.choose_central(tab?, paths.next()?, Expected::Database),
            Purpose::NewCentralFile => {
                self.choose_central(tab?, paths.next()?, Expected::Nothing);
            }
            Purpose::NewPlace => self.relocate(tab?, paths.next()?),
            Purpose::CentralToLoad => self.chosen_central_to_load(paths.next()?),
            Purpose::WorkingCopy => self.chosen_working_copy(&paths.next()?),
            Purpose::AddAttachment => self.add_attachment(tab?, paths.next()?),
            Purpose::SaveAttachment { number, .. } => {
                let content = self
                    .tab_mut(tab?)
                    .and_then(|tab| tab.take_outgoing(*number));
                match content {
                    Some(content) => self.write_attachment(tab?, paths.next()?, content),
                    // Whoever has chosen a file expects it to be there.
                    None => self.report_problem(tab, Error::Locked.code()),
                }
            }
            Purpose::Icons(goal) => self.read_icons(*goal, paths.collect()),
        }
        Some(())
    }

    /// The user does not want a file after all.
    fn not_chosen(&mut self, purpose: &Purpose, tab: Option<TabId>) {
        if let Purpose::SaveAttachment { number, .. } = purpose
            && let Some(tab) = tab.and_then(|id| self.tab_mut(id))
        {
            tab.take_outgoing(*number);
        }
    }

    pub(super) fn cancel_path(&mut self) {
        if let Some(request) = self.path_request.take() {
            self.not_chosen(&request.purpose, request.tab);
        }
    }

    /// Asks where an attachment is to be saved.
    pub(super) fn choose_file_for(&mut self, id: TabId, name: String, content: Attachment) {
        self.next_outgoing += 1;
        let number = self.next_outgoing;
        if let Some(tab) = self.tab_mut(id) {
            tab.outgoing.push((number, content));
            self.choose_file(Purpose::SaveAttachment { number, name });
        }
    }

    /// "Save copy as" for the database that is shown.
    pub(super) fn save_copy(&mut self) {
        if let Some(tab) = self.noticed_tab().and_then(|id| self.tab_mut(id)) {
            // The user tries it again.
            tab.notices
                .retain(|notice| notice.topic != Topic::CopyFailed);
            self.choose_file(Purpose::Copy);
        }
    }

    fn write_copy(&mut self, id: TabId, mut path: PathBuf) {
        if path.extension().is_none() {
            path.set_extension("kdbx");
        }
        let Some(tab) = self.tab(id) else { return };
        let job = match tab.session.copy_job(path.clone()) {
            Ok(job) => job,
            Err(error) => return self.report_problem(Some(id), error.code()),
        };
        self.exports += 1;
        self.jobs.run(
            move || job.run(),
            move |desk, result| {
                let error = match result {
                    Some(Ok(())) => "",
                    Some(Err(error)) => match error.code() {
                        problem::PATH_EXISTS => problem::COPY_EXISTS,
                        code => code,
                    },
                    None => problem::JOB_LOST,
                };
                let is_saved = error.is_empty();
                desk.export_ended(is_saved);
                let notice = Notice {
                    topic: if is_saved {
                        Topic::CopySaved
                    } else {
                        Topic::CopyFailed
                    },
                    error: error.into(),
                    first: path.to_string_lossy().as_ref().into(),
                    ..Notice::default()
                };
                desk.notify(Some(id), notice);
            },
        );
    }

    fn write_attachment(&mut self, id: TabId, path: PathBuf, content: Attachment) {
        self.exports += 1;
        // The dialog of the system has asked whether a file with this name may
        // be replaced.
        let job = ExportJob { content, path };
        self.jobs.run(
            move || job.run(),
            move |desk, result| {
                desk.export_ended(matches!(result, Some(Ok(()))));
                let code = match result {
                    Some(Ok(())) => return,
                    Some(Err(error)) => error.code(),
                    None => problem::JOB_LOST,
                };
                desk.report_problem(Some(id), code);
            },
        );
    }

    /// The program waits for such work before it ends. If a file could not be
    /// written, it goes on instead, so that the user learns of it.
    pub(super) fn export_ended(&mut self, is_written: bool) {
        self.exports = self.exports.saturating_sub(1);
        if !is_written {
            self.call_off_the_end();
        }
    }

    fn add_attachment(&mut self, id: TabId, path: PathBuf) {
        let name = file_name(&path);
        // Another editor can be open when the file was read.
        let editor = self.tab(id).and_then(|tab| tab.editor.as_ref());
        let Some(form) = editor.map(|editor| editor.id(id)) else {
            return;
        };
        self.begin_to_read(form);
        self.jobs.run(
            move || read_chosen(&path, LARGEST_ATTACHMENT, problem::ATTACHMENT_TOO_LARGE),
            move |desk, result| {
                let result = result.unwrap_or(Err(problem::JOB_LOST));
                let editor = desk.tab_mut(id).and_then(|tab| tab.editor.as_mut());
                let editor = editor.filter(|editor| editor.number == form.number);
                let is_added = editor.is_some_and(|editor| editor.add_attachment(&name, result));
                let result = desk.end_to_read(form, is_added);
                desk.report(id, result);
            },
        );
    }

    pub(super) fn show_path_request(&self, window: &MainWindow) {
        let page = window.global::<PathDialog>();
        let Some(request) = &self.path_request else {
            if page.get_open() {
                // It can hold the name of an attachment.
                page.set_path("".into());
                page.set_open(false);
            }
            return;
        };
        let texts = window.global::<FileDialogTexts>();
        page.set_title(texts.invoke_title(request.purpose.text()));
        page.set_saving(request.purpose.is_saving());
        page.set_problem(request.problem.into());
        page.set_open(true);
    }
}
