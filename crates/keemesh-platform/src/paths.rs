//! The folders of the program.

use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
};

/// The name of the folders of the program, as is usual on the platform.
const FOLDER: &str = if cfg!(windows) { "KeeMesh" } else { "keemesh" };

/// The folders of the program. They may not exist yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    /// For the configuration of this device.
    pub config: PathBuf,
    /// For what the program keeps for the user, such as copies with changes
    /// that could not be saved.
    pub data: PathBuf,
    /// Where the user keeps documents, if there is such a folder.
    pub documents: Option<PathBuf>,
}

impl AppPaths {
    /// The folders for the user who runs the program.
    ///
    /// # Errors
    ///
    /// * [`io::ErrorKind::NotFound`] if the user has no home folder,
    /// * [`io::ErrorKind::Unsupported`] on a platform where the folders are
    ///   not defined yet.
    pub fn of_system() -> io::Result<Self> {
        #[cfg(target_os = "linux")]
        return Self::by_xdg(
            |name| std::env::var_os(name),
            |path| std::fs::read_to_string(path).ok(),
        )
        .map(|paths| Self {
            documents: paths.documents.filter(|folder| folder.is_dir()),
            ..paths
        })
        .ok_or_else(|| io::ErrorKind::NotFound.into());
        #[cfg(windows)]
        {
            use crate::windows::{Folder, folder_of_user};
            let documents = folder_of_user(Folder::Documents).ok();
            Ok(Self {
                config: folder_of_user(Folder::Settings)?.join(FOLDER),
                data: folder_of_user(Folder::Data)?.join(FOLDER),
                documents: documents.filter(|folder| folder.is_dir()),
            })
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        Err(io::ErrorKind::Unsupported.into())
    }

    /// The folders by the "XDG Base Directory Specification", version 0.8.
    /// `variable` gives the value of a variable of the environment, `read` the
    /// content of a file.
    ///
    /// A relative path in a variable is invalid by the specification and is
    /// ignored: the place would depend on where the program was started.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fn by_xdg(
        variable: impl Fn(&str) -> Option<OsString>,
        read: impl Fn(&Path) -> Option<String>,
    ) -> Option<Self> {
        let absolute = |name| {
            let path = PathBuf::from(variable(name)?);
            path.is_absolute().then_some(path)
        };
        let base =
            |name, below_home| absolute(name).or_else(|| Some(absolute("HOME")?.join(below_home)));
        let config = base("XDG_CONFIG_HOME", ".config")?;
        let documents = || {
            let home = absolute("HOME")?;
            documents_folder(&read(&config.join("user-dirs.dirs"))?, &home)
        };
        Some(Self {
            documents: documents(),
            config: config.join(FOLDER),
            data: base("XDG_DATA_HOME", ".local/share")?.join(FOLDER),
        })
    }
}

/// The folder for documents in the file of xdg-user-dirs. Its lines have the
/// form `XDG_DOCUMENTS_DIR="$HOME/Documents"` or name an absolute path, with a
/// backslash before characters that mean something to a shell. The home folder
/// itself stands for "none".
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn documents_folder(file: &str, home: &Path) -> Option<PathBuf> {
    let value = file.lines().find_map(|line| {
        let value = line.trim().strip_prefix("XDG_DOCUMENTS_DIR=\"")?;
        value.strip_suffix('"')
    })?;
    let (folder, rest) = match value.strip_prefix("$HOME") {
        Some(rest) => (home, rest.strip_prefix('/')?),
        None => (Path::new(""), value),
    };
    let mut path = String::new();
    let mut characters = rest.chars();
    while let Some(character) = characters.next() {
        match character {
            '\\' => path.extend(characters.next()),
            character => path.push(character),
        }
    }
    let folder = folder.join(path);
    (folder.is_absolute() && folder != home).then_some(folder)
}

#[cfg(test)]
mod tests_everywhere {
    use super::*;

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn the_system_has_folders_for_the_program() {
        let paths = AppPaths::of_system().unwrap();
        assert!(paths.config.is_absolute() && paths.data.is_absolute());
        assert_ne!(paths.config, paths.data);
        assert!(paths.config.ends_with(FOLDER) && paths.data.ends_with(FOLDER));
        assert!(paths.documents.is_none_or(|folder| folder.is_dir()));
    }
}

// The paths of the test are absolute only where XDG applies.
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn paths(variables: &[(&str, &str)]) -> Option<(String, String)> {
        let find = |name: &str| {
            let found = variables.iter().find(|(key, _)| *key == name);
            found.map(|(_, value)| OsString::from(value))
        };
        let paths = AppPaths::by_xdg(find, |_| None)?;
        let text = |path: PathBuf| path.to_str().unwrap().to_owned();
        Some((text(paths.config), text(paths.data)))
    }

    #[test]
    fn folders_follow_the_variables() {
        let expected = |config: &str, data: &str| Some((config.to_owned(), data.to_owned()));
        assert_eq!(
            paths(&[("HOME", "/h")]),
            expected("/h/.config/keemesh", "/h/.local/share/keemesh")
        );
        let both = [("XDG_CONFIG_HOME", "/c"), ("XDG_DATA_HOME", "/d")];
        assert_eq!(paths(&both), expected("/c/keemesh", "/d/keemesh"));
        // Empty and relative values do not count.
        let wrong = [
            ("HOME", "/h"),
            ("XDG_CONFIG_HOME", ""),
            ("XDG_DATA_HOME", "data"),
        ];
        assert_eq!(
            paths(&wrong),
            expected("/h/.config/keemesh", "/h/.local/share/keemesh")
        );
    }

    #[test]
    fn documents_are_where_the_desktop_says() {
        let folder = |line: &str| {
            let file = format!("# made by a program\nXDG_MUSIC_DIR=\"/m\"\n{line}\n");
            documents_folder(&file, Path::new("/h"))
        };
        let set = |value: &str| folder(&format!("XDG_DOCUMENTS_DIR=\"{value}\""));
        assert_eq!(set("$HOME/Dokumente"), Some("/h/Dokumente".into()));
        assert_eq!(set("/data/texts"), Some("/data/texts".into()));
        assert_eq!(set("$HOME/a \\$ \\\"b\\\""), Some("/h/a $ \"b\"".into()));
        for none in ["$HOME", "$HOME/", "$HOMES/a", "/h", "relative", ""] {
            assert_eq!(set(none), None, "{none:?}");
        }
        assert_eq!(folder(""), None);
        assert_eq!(folder("#XDG_DOCUMENTS_DIR=\"/x\""), None);

        let home = |name: &str| (name == "HOME").then(|| OsString::from("/h"));
        let line = "XDG_DOCUMENTS_DIR=\"$HOME/D\"".to_owned();
        let read = |path: &Path| (path == "/h/.config/user-dirs.dirs").then(|| line.clone());
        let paths = AppPaths::by_xdg(home, read).unwrap();
        assert_eq!(paths.documents, Some("/h/D".into()));
    }

    #[test]
    fn without_a_home_folder_there_are_no_folders() {
        assert_eq!(paths(&[]), None);
        assert_eq!(paths(&[("HOME", "")]), None);
        assert_eq!(paths(&[("HOME", "relative")]), None);
        assert_eq!(paths(&[("XDG_CONFIG_HOME", "/c")]), None);
    }
}
