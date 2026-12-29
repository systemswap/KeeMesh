//! Entry point of the KeeMesh desktop program.
//!
//! It puts the parts together: the folders and the services of the system, the
//! window, and a database that was named when the program was started.

#![forbid(unsafe_code)]
// Windows would open a console for the program. The tests want to have one.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
// The entry point is the one place that talks to the terminal.
#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::{
    ffi::OsString,
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    process::ExitCode,
};

use keemesh_platform::{
    AppPaths, WipingAllocator, attach_terminal, forbid_memory_dumps, show_failure, system_language,
};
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
            attach_terminal();
            println!("KeeMesh {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        // Everything is over after a panic, so nobody sees what is half done.
        Task::Run(files) => match catch_unwind(AssertUnwindSafe(|| run(files))) {
            Ok(Ok(())) => ExitCode::SUCCESS,
            Ok(Err(error)) => fail(Failure::NoStart, &error.to_string()),
            // What has happened is printed already.
            Err(_) => fail(Failure::Unexpected, ""),
        },
    }
}

/// Why the program ends without having been closed.
#[derive(Debug, Clone, Copy)]
enum Failure {
    NoStart,
    Unexpected,
}

impl Failure {
    /// The sentence for the user. The translations of the window are not there yet, or not any
    /// more.
    fn text(self, language: Option<&str>) -> &'static str {
        let is_german = language.is_some_and(|language| language.starts_with("de"));
        match (self, is_german) {
            (Self::NoStart, false) => "KeeMesh cannot be started.",
            (Self::NoStart, true) => "KeeMesh kann nicht gestartet werden.",
            (Self::Unexpected, false) => {
                "KeeMesh has ended because of an error. What was saved before is not affected."
            }
            (Self::Unexpected, true) => {
                "KeeMesh wurde wegen eines Fehlers beendet. Was vorher gespeichert wurde, ist \
                 davon nicht betroffen."
            }
        }
    }
}

/// Says why the program ends, in the terminal and to the user.
fn fail(failure: Failure, reason: &str) -> ExitCode {
    attach_terminal();
    let text = failure.text(system_language().as_deref());
    eprintln!("KeeMesh: {} {reason}", failure.text(None));
    show_failure("KeeMesh", format!("{text}\n\n{reason}").trim_end());
    ExitCode::FAILURE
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
    fn a_failure_is_told_in_the_language_of_the_user() {
        for failure in [Failure::NoStart, Failure::Unexpected] {
            let english = failure.text(None);
            assert_eq!(failure.text(Some("en_GB")), english);
            assert_eq!(failure.text(Some("nl")), english);
            assert_ne!(failure.text(Some("de_DE")), english);
        }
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
