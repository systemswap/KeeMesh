//! What Windows knows of the user: the folders and the language.

use std::{ffi::OsString, io, os::windows::ffi::OsStringExt, path::PathBuf};

use windows::{
    Win32::{
        Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME},
        System::Com::CoTaskMemFree,
        UI::Shell::{
            FOLDERID_Documents, FOLDERID_LocalAppData, FOLDERID_RoamingAppData,
            KF_FLAG_DONT_VERIFY, SHGetKnownFolderPath,
        },
    },
    core::{GUID, PWSTR},
};

use super::system_error;

/// A folder of the user.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Folder {
    /// Settings that go with the user from one computer to the next.
    Settings,
    /// Data that stays on this computer.
    Data,
    Documents,
}

/// Where a folder of the user is. It may not exist yet.
///
/// The variables of the environment tell the same, but a program that starts this
/// one can have changed them, and nobody has to set them.
///
/// # Errors
///
/// The errors of the system.
pub(crate) fn folder_of_user(folder: Folder) -> io::Result<PathBuf> {
    let id: &GUID = match folder {
        Folder::Settings => &FOLDERID_RoamingAppData,
        Folder::Data => &FOLDERID_LocalAppData,
        Folder::Documents => &FOLDERID_Documents,
    };
    // SAFETY: The identifier is a constant. The system returns a text that ends with
    // a zero and belongs to the caller. It is copied and then given back once.
    #[allow(unsafe_code)]
    unsafe {
        let text = SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None).map_err(system_error)?;
        let path = OsString::from_wide(text.as_wide());
        CoTaskMemFree(Some(text.0.cast()));
        Ok(path.into())
    }
}

/// The language that the user has chosen for windows and menus, such as `de-DE`.
pub(crate) fn language_of_user() -> Option<String> {
    let (mut number, mut size) = (0, 0);
    // SAFETY: Without a place for the text, the system only tells its size.
    #[allow(unsafe_code)]
    unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &raw mut number, None, &raw mut size) }
        .ok()?;
    let mut list = vec![0; usize::try_from(size).ok()?];
    let place = PWSTR(list.as_mut_ptr());
    // SAFETY: The place has room for `size` characters, and the system writes no more.
    #[allow(unsafe_code)]
    unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &raw mut number,
            Some(place),
            &raw mut size,
        )
    }
    .ok()?;
    // The languages are separated by zeros. The first one is the one in use.
    let first = list.split(|character| *character == 0).next()?;
    let first = String::from_utf16(first).ok()?;
    (!first.is_empty()).then_some(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folders_are_those_of_the_user() {
        let folder = |folder| folder_of_user(folder).unwrap();
        let (settings, data) = (folder(Folder::Settings), folder(Folder::Data));
        assert!(settings.is_absolute() && data.is_absolute());
        assert_ne!(settings, data);
        assert_ne!(folder(Folder::Documents), data);
        // Nothing has changed the variables of the test.
        let variable = |name| std::env::var_os(name).map(PathBuf::from);
        assert_eq!(variable("APPDATA"), Some(settings));
        assert_eq!(variable("LOCALAPPDATA"), Some(data));
    }

    #[test]
    fn the_user_has_a_language() {
        let language = language_of_user().unwrap();
        let first = language.split('-').next().unwrap();
        assert!((2..=3).contains(&first.len()), "{language}");
        assert!(first.chars().all(|c| c.is_ascii_lowercase()), "{language}");
    }
}
