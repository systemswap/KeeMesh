//! Entry point of the KeeMesh desktop program.
//!
//! It puts the parts together: the folders and the services of the system, the
//! window, and a database that was named when the program was started.

#![forbid(unsafe_code)]
// The entry point is the one place that talks to the terminal.
#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::{ffi::OsString, path::PathBuf, process::ExitCode};

use keemesh_platform::{AppPaths, WipingAllocator, forbid_memory_dumps};
use keemesh_ui::{App, System};

/// The name under which the desktop finds the menu entry and with it the icon
/// of the window (REL-02a).
const APP_ID: &str = "KeeMesh";

/// Copies of secrets that others have made do not outlive their use (SEC-03).
#[global_allocator]
static MEMORY: WipingAllocator = WipingAllocator::new();

/// What the program was started for.
#[derive(Debug, PartialEq, Eq)]
enum Task {
    /// To show the window, with these databases.
    Run(Vec<PathBuf>),
    /// To print the version.
    Version,
}

impl Task {
    fn of_arguments(arguments: impl IntoIterator<Item = OsString>) -> Self {
        let arguments: Vec<OsString> = arguments.into_iter().collect();
        if arguments.first().is_some_and(|first| first == "--version") {
            return Self::Version;
        }
        // A file whose name begins with a dash comes after "--", as usual.
        let files = arguments.into_iter().filter(|argument| argument != "--");
        Self::Run(files.map(PathBuf::from).collect())
    }
}

fn main() -> ExitCode {
    match Task::of_arguments(std::env::args_os().skip(1)) {
        Task::Version => {
            println!("KeeMesh {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Task::Run(files) => match run(files) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("KeeMesh: {error}");
                ExitCode::FAILURE
            }
        },
    }
}

fn run(files: Vec<PathBuf>) -> Result<(), Box<dyn std::error::Error>> {
    // Where it is not possible, the program is as useful as before (SEC-45).
    let _ = forbid_memory_dumps();
    let paths = AppPaths::of_system()?;
    let folder = std::env::current_dir();
    let app = App::new(System::real(paths), APP_ID)?;
    for file in files {
        // The list of the start page keeps the path, and the next start can be
        // in another folder.
        let file = folder
            .as_ref()
            .map_or_else(|_| file.clone(), |folder| folder.join(&file));
        app.open(file);
    }
    app.run()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(arguments: &[&str]) -> Task {
        Task::of_arguments(arguments.iter().map(OsString::from))
    }

    #[test]
    fn files_are_opened_and_the_version_is_printed() {
        let files = |names: &[&str]| Task::Run(names.iter().map(PathBuf::from).collect());
        assert_eq!(task(&[]), files(&[]));
        assert_eq!(task(&["a.kdbx", "b.kdbx"]), files(&["a.kdbx", "b.kdbx"]));
        assert_eq!(task(&["--", "-a.kdbx"]), files(&["-a.kdbx"]));
        assert_eq!(task(&["--version"]), Task::Version);
    }
}
