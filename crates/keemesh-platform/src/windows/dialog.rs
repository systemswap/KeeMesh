//! The dialogs of Windows for choosing a file.

use std::{
    ffi::OsString,
    io,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf, absolute},
};

use windows::{
    Win32::{
        Foundation::ERROR_CANCELLED,
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree},
        UI::Shell::{
            Common::COMDLG_FILTERSPEC, FILEOPENDIALOGOPTIONS, FOS_ALLOWMULTISELECT,
            FOS_DONTADDTORECENT, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FileOpenDialog,
            FileSaveDialog, IFileDialog, IFileOpenDialog, IFileSaveDialog, IShellItem,
            SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
        },
    },
    core::PCWSTR,
};

use super::{apartment::in_apartment, system_error, wide, without_prefix};
use crate::{DialogRequest, FileDialog};

/// The dialogs of Windows.
#[derive(Debug)]
pub(crate) struct SystemDialog;

impl FileDialog for SystemDialog {
    fn open_file(&self, request: &DialogRequest) -> io::Result<Option<PathBuf>> {
        let request = Request::new(request)?;
        in_apartment(|| {
            let dialog = request.to_open(FILEOPENDIALOGOPTIONS(0))?;
            show(&dialog, || Ok(vec![result_of(&dialog)?]))
        })
        .map(first)
    }

    fn open_files(&self, request: &DialogRequest) -> io::Result<Vec<PathBuf>> {
        let request = Request::new(request)?;
        in_apartment(|| {
            let dialog = request.to_open(FOS_ALLOWMULTISELECT)?;
            show(&dialog, || results_of(&dialog))
        })
    }

    fn save_file(&self, request: &DialogRequest) -> io::Result<Option<PathBuf>> {
        let request = Request::new(request)?;
        in_apartment(|| {
            let dialog = request.to_save()?;
            show(&dialog, || Ok(vec![result_of(&dialog)?]))
        })
        .map(first)
    }
}

fn first(chosen: Vec<PathBuf>) -> Option<PathBuf> {
    chosen.into_iter().next()
}

/// A suggested name that the dialog shows as it is.
///
/// The dialog replaces the name of a variable of the system between two percent signs by
/// its value. The name of an attachment comes from a file that somebody else may have
/// written: it must not choose the folder, nor carry the name of the user away with what is
/// saved. A single sign has no meaning and stays.
fn without_variables(name: &str) -> String {
    if name.matches('%').count() < 2 {
        name.to_owned()
    } else {
        name.replace('%', "_")
    }
}

/// What a dialog shows, with texts as the system wants them.
struct Request {
    title: Vec<u16>,
    /// The name and the patterns of every filter.
    filters: Vec<(Vec<u16>, Vec<u16>)>,
    folder: Option<Vec<u16>>,
    file_name: Option<Vec<u16>>,
    /// What the dialog adds to a name without an ending. It asks about the file with
    /// the whole name then, if there is one.
    ending: Option<Vec<u16>>,
}

impl Request {
    fn new(request: &DialogRequest) -> io::Result<Self> {
        let filters = request.filters.iter();
        let filters = filters.map(|it| Ok((wide(&it.name)?, wide(it.patterns.join(";"))?)));
        // The desktop does not know the prefix for long paths.
        let folder = |path: &PathBuf| wide(without_prefix(absolute(path).ok()?)).ok();
        Ok(Self {
            title: wide(&request.title)?,
            filters: filters.collect::<io::Result<_>>()?,
            folder: request.folder.as_ref().and_then(folder),
            file_name: request
                .file_name
                .as_ref()
                .map(|name| wide(without_variables(name)))
                .transpose()?,
            ending: ending(request).map(wide).transpose()?,
        })
    }

    fn to_open(&self, options: FILEOPENDIALOGOPTIONS) -> io::Result<IFileOpenDialog> {
        // SAFETY: This thread is registered for COM until the object is released.
        #[allow(unsafe_code)]
        let dialog: IFileOpenDialog =
            unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }
                .map_err(system_error)?;
        self.fill(&dialog, options)?;
        Ok(dialog)
    }

    fn to_save(&self) -> io::Result<IFileSaveDialog> {
        // SAFETY: This thread is registered for COM until the object is released.
        #[allow(unsafe_code)]
        let dialog: IFileSaveDialog =
            unsafe { CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER) }
                .map_err(system_error)?;
        self.fill(&dialog, FILEOPENDIALOGOPTIONS(0))?;
        // SAFETY: The texts end with a zero, and the dialog copies them.
        #[allow(unsafe_code)]
        unsafe {
            if let Some(name) = &self.file_name {
                dialog
                    .SetFileName(PCWSTR(name.as_ptr()))
                    .map_err(system_error)?;
            }
            if let Some(ending) = &self.ending {
                dialog
                    .SetDefaultExtension(PCWSTR(ending.as_ptr()))
                    .map_err(system_error)?;
            }
        }
        Ok(dialog)
    }

    /// What both dialogs have in common.
    fn fill(&self, dialog: &IFileDialog, options: FILEOPENDIALOGOPTIONS) -> io::Result<()> {
        let filters = self.filters.iter();
        let filters: Vec<_> = filters
            .map(|(name, patterns)| COMDLG_FILTERSPEC {
                pszName: PCWSTR(name.as_ptr()),
                pszSpec: PCWSTR(patterns.as_ptr()),
            })
            .collect();
        // SAFETY: All texts end with a zero, and the dialog copies them. The object
        // belongs to this thread.
        #[allow(unsafe_code)]
        unsafe {
            // Only what has a path can be chosen. The list of recent files of the desktop
            // is not told where the databases are.
            let options = options | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | FOS_DONTADDTORECENT;
            let usual = dialog.GetOptions().map_err(system_error)?;
            dialog.SetOptions(usual | options).map_err(system_error)?;
            dialog
                .SetTitle(PCWSTR(self.title.as_ptr()))
                .map_err(system_error)?;
            // The first filter is the one at the beginning. Without any, the dialog shows
            // all files.
            if !filters.is_empty() {
                dialog.SetFileTypes(&filters).map_err(system_error)?;
                dialog.SetFileTypeIndex(1).map_err(system_error)?;
            }
            if let Some(folder) = &self.folder {
                // If it is gone, the dialog begins where it was the last time.
                let folder = SHCreateItemFromParsingName(PCWSTR(folder.as_ptr()), None);
                let _ = folder.and_then(|folder: IShellItem| dialog.SetFolder(&folder));
            }
        }
        Ok(())
    }
}

/// The ending in the first filter, if it has only one.
fn ending(request: &DialogRequest) -> Option<&str> {
    let [pattern] = request.filters.first()?.patterns.as_slice() else {
        return None;
    };
    let ending = pattern.strip_prefix("*.")?;
    (!ending.is_empty() && !ending.contains(['*', '?', '.'])).then_some(ending)
}

/// Shows a dialog until the user has decided, and asks for the result. Nothing is
/// chosen if the user has cancelled.
fn show(
    dialog: &IFileDialog,
    result: impl FnOnce() -> io::Result<Vec<PathBuf>>,
) -> io::Result<Vec<PathBuf>> {
    // SAFETY: The object belongs to this thread. Without a parent, the dialog is a window
    // of its own.
    #[allow(unsafe_code)]
    match unsafe { dialog.Show(None) } {
        Ok(()) => result(),
        Err(error) if error.code() == ERROR_CANCELLED.to_hresult() => Ok(Vec::new()),
        Err(error) => Err(system_error(error)),
    }
}

fn result_of(dialog: &IFileDialog) -> io::Result<PathBuf> {
    // SAFETY: The object belongs to this thread.
    #[allow(unsafe_code)]
    unsafe { dialog.GetResult() }
        .map_err(system_error)
        .and_then(|item| path_of(&item))
}

/// All of them, or an error if one has no path: nobody would learn that it was left out.
fn results_of(dialog: &IFileOpenDialog) -> io::Result<Vec<PathBuf>> {
    // SAFETY: The objects belong to this thread, and the numbers are below the count.
    #[allow(unsafe_code)]
    unsafe {
        let items = dialog.GetResults().map_err(system_error)?;
        let count = items.GetCount().map_err(system_error)?;
        let item = |number| items.GetItemAt(number).map_err(system_error);
        (0..count).map(|number| path_of(&item(number)?)).collect()
    }
}

fn path_of(item: &IShellItem) -> io::Result<PathBuf> {
    // SAFETY: The system returns a text that ends with a zero and belongs to the caller.
    // It is copied and then given back once.
    #[allow(unsafe_code)]
    unsafe {
        let text = item
            .GetDisplayName(SIGDN_FILESYSPATH)
            .map_err(|_| io::Error::from(io::ErrorKind::Unsupported))?;
        let path = OsString::from_wide(text.as_wide());
        CoTaskMemFree(Some(text.0.cast()));
        Ok(Path::new(&path).to_owned())
    }
}

/// No test shows a dialog: nobody is there to close it.
#[cfg(test)]
mod tests {
    use windows::core::PWSTR;

    use super::*;
    use crate::{FileFilter, testing::TestFolder};

    fn filter(patterns: &[&str]) -> FileFilter {
        FileFilter {
            name: "Invented".to_owned(),
            patterns: patterns.iter().map(|it| (*it).to_owned()).collect(),
        }
    }

    #[allow(unsafe_code)]
    fn text(text: PWSTR) -> String {
        // SAFETY: As in `path_of`.
        unsafe {
            let copy = text.to_string().unwrap();
            CoTaskMemFree(Some(text.0.cast()));
            copy
        }
    }

    #[test]
    fn a_suggested_name_contains_no_variable() {
        for (name, shown) in [
            ("Invoice.pdf", "Invoice.pdf"),
            ("100 %.pdf", "100 %.pdf"),
            ("%APPDATA%", "_APPDATA_"),
            ("50 % of 100 %.pdf", "50 _ of 100 _.pdf"),
        ] {
            let request = DialogRequest {
                file_name: Some(name.to_owned()),
                ..DialogRequest::default()
            };
            let name = Request::new(&request).unwrap().file_name;
            assert_eq!(name, Some(wide(shown).unwrap()));
        }
    }

    #[test]
    fn only_one_simple_ending_is_added() {
        let ending = |filters: Vec<FileFilter>| {
            let request = DialogRequest {
                filters,
                ..DialogRequest::default()
            };
            super::ending(&request).map(str::to_owned)
        };
        let databases = filter(&["*.kdbx"]);
        assert_eq!(
            ending(vec![databases.clone(), filter(&["*"])]).as_deref(),
            Some("kdbx")
        );
        for other in [
            &["*"][..],
            &["*.png", "*.jpg"],
            &["*.*"],
            &["a*"],
            &["*."],
            &[],
        ] {
            assert_eq!(
                ending(vec![filter(other), databases.clone()]),
                None,
                "{other:?}"
            );
        }
        assert_eq!(ending(Vec::new()), None);
    }

    #[test]
    #[allow(unsafe_code)]
    fn a_dialog_has_what_was_asked_for() {
        let folder = TestFolder::new();
        let request = DialogRequest {
            title: "Invented \u{E9}".to_owned(),
            filters: vec![filter(&["*.kdbx"]), filter(&["*"])],
            folder: Some(folder.path().to_owned()),
            file_name: Some("Family.kdbx".to_owned()),
        };
        let request = Request::new(&request).unwrap();
        in_apartment(|| {
            // SAFETY: The objects belong to this thread.
            unsafe {
                let save = request.to_save()?;
                let options = save.GetOptions().unwrap();
                assert!(options.contains(FOS_FORCEFILESYSTEM | FOS_DONTADDTORECENT));
                assert!(!options.contains(FOS_ALLOWMULTISELECT));
                assert_eq!(text(save.GetFileName().unwrap()), "Family.kdbx");
                assert_eq!(save.GetFileTypeIndex().unwrap(), 1);
                let start = path_of(&save.GetFolder().unwrap())?;
                assert!(crate::files::is_same_file(&start, folder.path())?);

                let open = request.to_open(FOS_ALLOWMULTISELECT)?;
                assert!(open.GetOptions().unwrap().contains(FOS_ALLOWMULTISELECT));
            }
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn a_folder_that_is_gone_is_no_error() {
        let request = DialogRequest {
            folder: Some(r"C:\missing folder\below".into()),
            ..DialogRequest::default()
        };
        let request = Request::new(&request).unwrap();
        in_apartment(|| request.to_open(FILEOPENDIALOGOPTIONS(0)).map(drop)).unwrap();
        let request = DialogRequest {
            title: "a\0b".to_owned(),
            ..DialogRequest::default()
        };
        assert!(Request::new(&request).is_err());
    }
}
