//! Doubles for the capabilities of the system, and a folder for tests. The
//! program itself uses nothing of this.

use std::{
    collections::VecDeque,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
};

use keemesh_core::secret::SecretText;

use crate::{Clipboard, DialogRequest, FileDialog, Trash};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A clipboard in memory. Copies of it are the same clipboard, so a test
/// keeps one and hands out another one.
#[derive(Debug, Clone, Default)]
pub struct MemoryClipboard(Arc<Mutex<Content>>);

#[derive(Debug, Default)]
struct Content {
    text: Option<String>,
    own: Option<String>,
    is_broken: bool,
}

impl MemoryClipboard {
    /// The text that every program sees.
    #[must_use]
    pub fn text(&self) -> Option<String> {
        lock(&self.0).text.clone()
    }

    /// Another program copies a text.
    pub fn put(&self, text: &str) {
        lock(&self.0).text = Some(text.to_owned());
    }

    /// From now on, every access fails or works again.
    pub fn set_broken(&self, is_broken: bool) {
        lock(&self.0).is_broken = is_broken;
    }

    fn content(&self) -> io::Result<MutexGuard<'_, Content>> {
        let content = lock(&self.0);
        if content.is_broken {
            return Err(io::ErrorKind::ResourceBusy.into());
        }
        Ok(content)
    }
}

impl Clipboard for MemoryClipboard {
    fn copy(&mut self, secret: &str) -> io::Result<()> {
        let mut content = self.content()?;
        content.text = Some(secret.to_owned());
        content.own = Some(secret.to_owned());
        Ok(())
    }

    fn clear_own(&mut self) -> io::Result<bool> {
        let mut content = self.content()?;
        let own = content.own.take();
        let is_own = own.is_some() && own == content.text;
        if is_own {
            content.text = None;
        }
        Ok(is_own)
    }

    fn read(&mut self) -> io::Result<Option<SecretText>> {
        Ok(self.content()?.text.clone().map(SecretText::from))
    }
}

/// A dialog that answers by itself.
#[derive(Debug, Default)]
pub struct AnswerDialog {
    answers: Mutex<VecDeque<Vec<PathBuf>>>,
    requests: Mutex<Vec<DialogRequest>>,
}

impl AnswerDialog {
    /// A dialog with these answers, one for each call. After the last one
    /// there is no dialog any more.
    #[must_use]
    pub fn new(answers: impl IntoIterator<Item = Option<PathBuf>>) -> Self {
        Self {
            answers: Mutex::new(answers.into_iter().map(Vec::from_iter).collect()),
            requests: Mutex::default(),
        }
    }

    /// Adds an answer with several files, after those that are there already.
    pub fn answer_later(&self, files: Vec<PathBuf>) {
        lock(&self.answers).push_back(files);
    }

    /// What was asked so far.
    #[must_use]
    pub fn requests(&self) -> Vec<DialogRequest> {
        lock(&self.requests).clone()
    }

    fn answer(&self, request: &DialogRequest) -> io::Result<Vec<PathBuf>> {
        lock(&self.requests).push(request.clone());
        let answer = lock(&self.answers).pop_front();
        answer.ok_or_else(|| io::ErrorKind::Unsupported.into())
    }
}

impl FileDialog for AnswerDialog {
    fn open_file(&self, request: &DialogRequest) -> io::Result<Option<PathBuf>> {
        self.answer(request).map(|files| files.into_iter().next())
    }

    fn open_files(&self, request: &DialogRequest) -> io::Result<Vec<PathBuf>> {
        self.answer(request)
    }

    fn save_file(&self, request: &DialogRequest) -> io::Result<Option<PathBuf>> {
        self.open_file(request)
    }
}

/// A trash that is a folder, or one that takes nothing.
#[derive(Debug, Default)]
pub struct FolderTrash(Option<PathBuf>);

impl FolderTrash {
    /// A trash in this folder. [`FolderTrash::default`] takes nothing.
    #[must_use]
    pub fn new(folder: PathBuf) -> Self {
        Self(Some(folder))
    }
}

impl Trash for FolderTrash {
    fn take(&self, path: &Path, _: &File) -> io::Result<()> {
        let (Some(folder), Some(name)) = (&self.0, path.file_name()) else {
            return Err(io::ErrorKind::Unsupported.into());
        };
        fs::rename(path, folder.join(name))
    }
}

/// An empty folder that is removed at the end of a test.
#[derive(Debug)]
pub struct TestFolder(PathBuf);

impl TestFolder {
    /// A new folder in the folder for temporary files.
    ///
    /// # Panics
    ///
    /// The folder cannot be created.
    #[must_use]
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("keemesh-test-{}-{number}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).expect("a folder for the test");
        Self(path)
    }

    /// The folder.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.0
    }

    /// The names of everything in the folder, in their order.
    ///
    /// # Panics
    ///
    /// The folder cannot be read.
    #[must_use]
    pub fn names(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.0).expect("the folder of the test");
        let name = |entry: io::Result<fs::DirEntry>| {
            let name = entry.expect("the folder of the test").file_name();
            name.to_string_lossy().into_owned()
        };
        let mut names: Vec<String> = entries.map(name).collect();
        names.sort();
        names
    }
}

impl Drop for TestFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Says that a test cannot do its work because a tool is not installed.
///
/// # Panics
///
/// `KEEMESH_NO_SKIPS` asks for every check: it is `all`, or `all except` with
/// the names of other tools.
#[allow(clippy::print_stderr)]
pub fn skip(tool: &str, reason: &str) {
    let rule = std::env::var("KEEMESH_NO_SKIPS").unwrap_or_default();
    let is_exception = rule.split([',', ' ']).skip(2).any(|name| name == tool);
    assert!(
        rule.is_empty() || is_exception,
        "every check is asked for, but {tool}: {reason}"
    );
    eprintln!("SKIPPED: {tool}: {reason}");
}
