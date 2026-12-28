//! The folders of the program.

use std::{ffi::OsString, io, path::PathBuf};

/// The name of the folders of the program.
const FOLDER: &str = "keemesh";

/// The folders of the program. They may not exist yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    /// For the configuration of this device.
    pub config: PathBuf,
    /// For databases that the user has not put anywhere else.
    pub data: PathBuf,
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
        return Self::by_xdg(|name| std::env::var_os(name))
            .ok_or_else(|| io::ErrorKind::NotFound.into());
        #[cfg(not(target_os = "linux"))]
        Err(io::ErrorKind::Unsupported.into())
    }

    /// The folders by the "XDG Base Directory Specification", version 0.8.
    /// `variable` gives the value of a variable of the environment.
    ///
    /// A relative path in a variable is invalid by the specification and is
    /// ignored: the place would depend on where the program was started.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fn by_xdg(variable: impl Fn(&str) -> Option<OsString>) -> Option<Self> {
        let absolute = |name| {
            let path = PathBuf::from(variable(name)?);
            path.is_absolute().then_some(path)
        };
        let folder = |name, below_home| {
            let base = absolute(name).or_else(|| Some(absolute("HOME")?.join(below_home)))?;
            Some(base.join(FOLDER))
        };
        Some(Self {
            config: folder("XDG_CONFIG_HOME", ".config")?,
            data: folder("XDG_DATA_HOME", ".local/share")?,
        })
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
        let paths = AppPaths::by_xdg(find)?;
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
    fn without_a_home_folder_there_are_no_folders() {
        assert_eq!(paths(&[]), None);
        assert_eq!(paths(&[("HOME", "")]), None);
        assert_eq!(paths(&[("HOME", "relative")]), None);
        assert_eq!(paths(&[("XDG_CONFIG_HOME", "/c")]), None);
    }
}
