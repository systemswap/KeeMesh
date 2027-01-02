//! Entry point of the KeeMesh desktop program.
//!
//! It puts the parts together: the folders and the services of the system, the
//! window, and a database that was named when the program was started. If the
//! program runs already, that one gets the database (CFG-06).

#![forbid(unsafe_code)]
// Windows would open a console for the program. The tests want to have one.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
// The entry point is the one place that talks to the terminal.
#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::{
    ffi::OsString,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Component, Path, PathBuf, absolute},
    process::ExitCode,
};

use keemesh_platform::{
    AppPaths, Request, Start, StartError, StartMark, WipingAllocator, attach_terminal, claim,
    files::real_path, forbid_memory_dumps, show_failure, system_language,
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

/// The full path of a file that was named at the start.
///
/// The list of the start page keeps the path, and the next start can be in
/// another folder. So can the program that runs already.
fn full_path(file: &Path) -> PathBuf {
    let Ok(path) = absolute(file) else {
        return file.to_owned();
    };
    // A file is known by its path, so "folder/../file" would be another one
    // than "file". Links stay as they are where nothing leads upwards.
    if !path.components().any(|part| part == Component::ParentDir) {
        return path;
    }
    let resolved = || Some(real_path(path.parent()?).ok()?.join(path.file_name()?));
    resolved().unwrap_or(path)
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
            Ok(Err((failure, reason))) => fail(failure, &reason),
            // What has happened is printed already.
            Err(_) => fail(Failure::Unexpected, ""),
        },
    }
}

/// Why the program ends without having been closed.
#[derive(Debug, Clone, Copy)]
enum Failure {
    NoStart,
    /// The program runs already, and nothing more is known of it.
    NoAnswer,
    OtherVersion,
    TooManyFiles,
    Unexpected,
}

impl From<StartError> for Failure {
    fn from(error: StartError) -> Self {
        match error {
            StartError::NoAnswer => Self::NoAnswer,
            StartError::OtherVersion => Self::OtherVersion,
            StartError::TooManyFiles => Self::TooManyFiles,
            StartError::UnknownFolder => Self::NoStart,
        }
    }
}

impl Failure {
    /// The sentence for the user. The translations of the window are not there yet, or not any
    /// more.
    fn text(self, language: Option<&str>) -> &'static str {
        let is_german = language.is_some_and(|language| language.starts_with("de"));
        match (self, is_german) {
            (Self::NoStart, false) => "KeeMesh cannot be started.",
            (Self::NoStart, true) => "KeeMesh kann nicht gestartet werden.",
            (Self::NoAnswer, false) => {
                "KeeMesh is running already, but it does not answer. It may still be closing, or \
                 it is open on another computer with the same settings. Close it there and try \
                 again."
            }
            (Self::NoAnswer, true) => {
                "KeeMesh l\u{E4}uft bereits, antwortet aber nicht. Vielleicht wird es gerade \
                 beendet, oder es ist auf einem anderen Computer mit denselben Einstellungen \
                 ge\u{F6}ffnet. Schlie\u{DF}en Sie es dort und versuchen Sie es noch einmal."
            }
            (Self::OtherVersion, false) => {
                "Another version of KeeMesh is running. Close it and try again."
            }
            (Self::OtherVersion, true) => {
                "Eine andere Version von KeeMesh l\u{E4}uft bereits. Schlie\u{DF}en Sie sie und \
                 versuchen Sie es noch einmal."
            }
            (Self::TooManyFiles, false) => "These are too many files to open them at once.",
            (Self::TooManyFiles, true) => {
                "Das sind zu viele Dateien, um sie auf einmal zu \u{F6}ffnen."
            }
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
    let line = format!("KeeMesh: {} {reason}", failure.text(None));
    eprintln!("{}", line.trim_end());
    show_failure("KeeMesh", format!("{text}\n\n{reason}").trim_end());
    ExitCode::FAILURE
}

/// Runs the program until the user closes it, or hands the files over. The error has what the
/// system says about it.
fn run(files: Vec<PathBuf>) -> Result<(), (Failure, String)> {
    fn no_start(error: impl std::error::Error) -> (Failure, String) {
        (Failure::NoStart, error.to_string())
    }
    // Where it is not possible, the program is as useful as before (SEC-45).
    let _ = forbid_memory_dumps();
    let paths = AppPaths::of_system().map_err(no_start)?;
    let request = Request {
        files: files.iter().map(|file| full_path(file)).collect(),
        mark: StartMark::of_environment(),
    };
    // Before anything reads the configuration (CFG-06). A program that only
    // hands over needs no screen.
    let mut instance = match claim(&paths.config, &request) {
        Ok(Start::First(instance)) => instance,
        Ok(Start::HandedOver) => return Ok(()),
        Err(StartError::UnknownFolder) => return Err(no_start(StartError::UnknownFolder)),
        // The sentence for the user says everything.
        Err(error) => return Err((error.into(), String::new())),
    };
    // Dropped before `instance`: the next program may only start when this one
    // does not write any more.
    let app = App::new(System::real(paths), APP_ID).map_err(no_start)?;
    for file in request.files {
        app.open(file);
    }
    app.hear(instance.handovers());
    app.run().map_err(no_start)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(arguments: &[&str]) -> Task {
        Task::of_arguments(arguments.iter().map(OsString::from))
    }

    #[test]
    fn a_failure_is_told_in_the_language_of_the_user() {
        for failure in [
            Failure::NoStart,
            Failure::NoAnswer,
            Failure::OtherVersion,
            Failure::TooManyFiles,
            Failure::Unexpected,
        ] {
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

    #[test]
    fn a_file_has_one_path_wherever_it_was_named() {
        let folder = std::env::current_dir().unwrap();
        let real = real_path(&folder).unwrap();
        let full = |name: &str| full_path(Path::new(name));
        assert_eq!(full("a.kdbx"), folder.join("a.kdbx"));
        assert_eq!(full("./a.kdbx"), folder.join("a.kdbx"));
        assert_eq!(real_path(full("src/..").as_path()).unwrap(), real);
        assert_eq!(full("src/../a.kdbx").parent(), Some(real.as_path()));
        assert_eq!(full_path(&folder.join("a.kdbx")), folder.join("a.kdbx"));
        // A folder that is not there cannot be resolved, but the path is complete.
        assert!(full("missing/../a.kdbx").is_absolute());
    }
}
