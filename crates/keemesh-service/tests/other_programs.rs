//! Another program opens what was saved, and changes a file that is open here
//! (DB-07 to DB-09).
//!
//! Without `keepassxc-cli` the tests say so and pass, see
//! [`keemesh_platform::testing::skip`].

use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

use keemesh_core::{crypto::NoControl, edit, kdbx::Confirmed, secret::SecretText};
use keemesh_platform::testing::{TestFolder, skip};
use keemesh_service::{
    AppPaths, CreateJob, Credentials, FileState, SaveReport, Session, read_key_file,
};

const PASSWORD: &str = "Invented passphrase \u{E4}\u{20AC} 3";

/// The other program, with a home folder of its own: it never sees the
/// settings of the user.
struct Cli(TestFolder);

impl Cli {
    fn find() -> Option<Self> {
        let cli = Self(TestFolder::new());
        let found = cli.command().arg("--version").output();
        if found.is_ok_and(|output| output.status.success()) {
            return Some(cli);
        }
        skip("keepassxc-cli", "not installed");
        None
    }

    fn command(&self) -> Command {
        let mut command = Command::new("keepassxc-cli");
        command.env("HOME", self.0.path()).env("LC_ALL", "C.UTF-8");
        for name in ["XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"] {
            command.env(name, self.0.path());
        }
        command
    }

    /// Runs a command with a database and returns what the program says.
    fn run(&self, file: &Path, arguments: &[&str]) -> String {
        let (action, rest) = arguments.split_first().unwrap();
        let mut command = self.command();
        command.args([action, "--quiet"]).arg(file).args(rest);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        let mut input = child.stdin.take().unwrap();
        writeln!(input, "{PASSWORD}").unwrap();
        drop(input);
        let output = child.wait_with_output().unwrap();
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{text}{error}");
        text
    }

    fn titles(&self, file: &Path) -> Vec<String> {
        let list = self.run(file, &["ls"]);
        let mut titles: Vec<String> = list.lines().map(str::to_owned).collect();
        titles.sort();
        titles
    }
}

fn credentials() -> Credentials {
    Credentials {
        password: Some(SecretText::from(PASSWORD.to_owned())),
        key_file: None,
    }
}

fn create(path: &Path) -> Session {
    let job = CreateJob {
        path: path.to_owned(),
        name: "Example".into(),
        credentials: credentials(),
    };
    let mut session = Session::new(path.to_owned());
    assert!(session.unlocked(job.run(&NoControl).unwrap()));
    session
}

fn add(session: &mut Session, title: &str) {
    let add = |database: &mut _, now| {
        let mut version = edit::new_entry(database)?;
        version.set_field("Title", title.into(), false);
        version.set_field(
            "Password",
            format!("secret of {title}").as_str().into(),
            true,
        );
        edit::add_entry(database, database.root.uuid, version, now)
    };
    session.change(add).unwrap();
}

fn save(session: &mut Session) -> SaveReport {
    let saved = session.save_job().unwrap().unwrap().run().unwrap();
    session.saved(saved)
}

fn titles(session: &Session) -> Vec<String> {
    let entries = &session.database().unwrap().root.entries;
    let mut titles: Vec<String> = entries
        .iter()
        .map(|entry| entry.current.title().to_owned())
        .collect();
    titles.sort();
    titles
}

#[test]
fn another_program_opens_every_file() {
    let Some(cli) = Cli::find() else {
        return;
    };
    let folder = TestFolder::new();
    let path = folder.path().join("example.kdbx");
    let mut session = create(&path);
    // This is how the program shows a group without entries.
    assert_eq!(cli.titles(&path), ["[empty]"]);
    for title in ["Mail", "Bank", "\u{D6}ffnung"] {
        add(&mut session, title);
        assert_eq!(save(&mut session), SaveReport::Done);
        assert_eq!(cli.titles(&path), titles(&session));
    }
    let password = cli.run(
        &path,
        &[
            "show",
            "--show-protected",
            "--attributes",
            "Password",
            "Mail",
        ],
    );
    assert_eq!(password.trim_end(), "secret of Mail");

    let copy = folder.path().join("copy.kdbx");
    session.copy_job(copy.clone()).unwrap().run().unwrap();
    assert_eq!(cli.titles(&copy), titles(&session));
    let paths = AppPaths {
        config: folder.path().join("config"),
        data: folder.path().join("data"),
        documents: None,
    };
    let rescued = session.rescue_job(&paths).unwrap().run().unwrap();
    assert_eq!(cli.titles(rescued.path()), titles(&session));
}

#[test]
fn a_change_by_another_program_survives() {
    let Some(cli) = Cli::find() else {
        return;
    };
    let folder = TestFolder::new();
    let path = folder.path().join("example.kdbx");
    let mut session = create(&path);
    add(&mut session, "First");
    save(&mut session);

    // While the database is open here.
    cli.run(&path, &["add", "Foreign"]);
    let state = session.look_job().unwrap().run().unwrap();
    assert_eq!(state, FileState::Changed);
    add(&mut session, "Own");
    let beside = folder.path().join("example (KeeMesh 1).kdbx");
    assert_eq!(save(&mut session), SaveReport::SavedBeside(beside.clone()));
    assert_eq!(cli.titles(&path), ["First", "Foreign"]);
    assert_eq!(cli.titles(&beside), ["First", "Own"]);

    // Both files open here as well.
    let mut other = Session::new(path);
    let job = other.unlock_job(credentials(), Confirmed::nothing());
    assert!(other.unlocked(job.run(&NoControl).unwrap()));
    assert_eq!(titles(&other), ["First", "Foreign"]);
}

#[test]
fn a_key_file_belongs_to_the_key() {
    let Some(cli) = Cli::find() else {
        return;
    };
    let folder = TestFolder::new();
    let key = folder.path().join("example.key");
    std::fs::write(&key, [7; 32]).unwrap();
    let path = folder.path().join("example.kdbx");
    let job = CreateJob {
        path: path.clone(),
        name: "Example".into(),
        credentials: Credentials {
            key_file: Some(read_key_file(&key).unwrap()),
            ..credentials()
        },
    };
    let mut session = Session::new(path.clone());
    session.unlocked(job.run(&NoControl).unwrap());
    add(&mut session, "Mail");
    save(&mut session);
    let list = cli.run(&path, &["ls", "--key-file", key.to_str().unwrap()]);
    assert_eq!(list.trim_end(), "Mail");
}
