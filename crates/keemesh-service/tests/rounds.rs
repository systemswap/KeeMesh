//! This program and another one take turns with the same file (DB-09). Nobody may bring the
//! other one to write for ever, and a file in which nothing is missing stays as it is.
//!
//! Without the other programs the tests say so and pass, see
//! [`keemesh_platform::testing::skip`].

use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::Duration,
};

use keemesh_core::{
    crypto::NoControl,
    edit::{self, GroupProperties},
    kdbx::Confirmed,
    model::{Database, Time},
    secret::SecretText,
};
use keemesh_platform::testing::{TestFolder, skip};
use keemesh_service::{AppPaths, CreateJob, Credentials, SaveReport, Session, config::Config};

const PASSWORD: &str = "invented passphrase 3";

/// A program that changes a file.
enum Other {
    /// `keepassxc-cli`, with a home folder of its own.
    Cli(TestFolder),
    /// The original, over the script that `KEEMESH_KPSCRIPT` names.
    Original(PathBuf),
}

impl Other {
    fn cli() -> Option<Self> {
        let home = TestFolder::new();
        let found = Command::new("keepassxc-cli").arg("--version").output();
        if found.is_ok_and(|output| output.status.success()) {
            return Some(Self::Cli(home));
        }
        skip("keepassxc-cli", "not installed");
        None
    }

    fn original() -> Option<Self> {
        let program = std::env::var_os("KEEMESH_KPSCRIPT");
        if program.is_none() {
            skip("KPScript", "KEEMESH_KPSCRIPT is not set");
        }
        program.map(|program| Self::Original(program.into()))
    }

    fn cli_command(home: &TestFolder, file: &Path, arguments: &[&str]) -> String {
        let (action, rest) = arguments.split_first().unwrap();
        let mut command = Command::new("keepassxc-cli");
        command.env("HOME", home.path()).env("LC_ALL", "C.UTF-8");
        for name in ["XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"] {
            command.env(name, home.path());
        }
        command.args([action, "--quiet"]).arg(file).args(rest);
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = command.spawn().unwrap();
        writeln!(child.stdin.take().unwrap(), "{PASSWORD}").unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{arguments:?}");
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn script(program: &Path, file: &Path, arguments: &[&str]) {
        let mut command = Command::new(program);
        command.arg(arguments[0]).arg(file);
        command.arg(format!("-pw:{PASSWORD}"));
        let output = command.args(&arguments[1..]).output().unwrap();
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        assert!(text.contains("OK:"), "{arguments:?}: {text}");
    }

    fn add(&self, file: &Path, title: &str) {
        match self {
            Self::Cli(home) => {
                Self::cli_command(home, file, &["add", "--username", "somebody", title]);
            }
            Self::Original(program) => {
                let title = format!("-Title:{title}");
                Self::script(
                    program,
                    file,
                    &["-c:AddEntry", &title, "-UserName:somebody"],
                );
            }
        }
    }

    fn change(&self, file: &Path, title: &str, user: &str) {
        match self {
            Self::Cli(home) => {
                Self::cli_command(home, file, &["edit", "--username", user, title]);
            }
            Self::Original(program) => {
                let title = format!("-ref-Title:{title}");
                let user = format!("-set-UserName:{user}");
                let arguments = ["-c:EditEntry", &title, &user, "-CreateBackup"];
                Self::script(program, file, &arguments);
            }
        }
    }

    fn remove(&self, file: &Path, title: &str) {
        match self {
            Self::Cli(home) => {
                Self::cli_command(home, file, &["rm", title]);
            }
            Self::Original(program) => {
                let title = format!("-ref-Title:{title}");
                Self::script(
                    program,
                    file,
                    &["-c:MoveEntry", &title, "-GroupName:Elsewhere"],
                );
            }
        }
    }
}

struct Place {
    folder: TestFolder,
    path: PathBuf,
    session: Session,
}

fn credentials() -> Credentials {
    Credentials {
        password: Some(SecretText::from(PASSWORD.to_owned())),
        key_file: None,
    }
}

impl Place {
    fn new() -> Self {
        let folder = TestFolder::new();
        let path = folder.path().join("example.kdbx");
        let job = CreateJob {
            path: path.clone(),
            name: "Example".into(),
            credentials: credentials(),
        };
        let mut session = Session::new(path.clone());
        assert!(session.unlocked(job.run(&NoControl).unwrap()));
        let group = |database: &mut Database, now| {
            let properties = GroupProperties {
                name: "Elsewhere".into(),
                ..GroupProperties::default()
            };
            edit::add_group(database, database.root.uuid, &properties, now)
        };
        session.change(group).unwrap();
        Self {
            folder,
            path,
            session,
        }
    }

    fn add(&mut self, title: &str) {
        let add = |database: &mut Database, now: Time| {
            let mut version = edit::new_entry(database)?;
            version.set_field("Title", title.into(), false);
            let now = Time::from_seconds(now.seconds() - 300);
            edit::add_entry(database, database.root.uuid, version, now)
        };
        self.session.change(add).unwrap();
    }

    /// Changes an entry as if it was done some seconds ago.
    fn change(&mut self, title: &str, user: &str, ago: i64) {
        let change = |database: &mut Database, now: Time| {
            let mut entries = database.root.entries.iter();
            let entry = entries.find(|entry| entry.current.title() == title);
            let mut version = entry.unwrap().current.clone();
            version.set_field("UserName", user.into(), false);
            let now = Time::from_seconds(now.seconds() - ago);
            edit::change_entry(database, version.uuid, version, now)
        };
        assert!(self.session.change(change).unwrap());
    }

    fn save_all(&mut self) -> Vec<SaveReport> {
        let mut reports = Vec::new();
        while let Some(job) = self.session.save_job().unwrap() {
            reports.push(self.session.saved(job.run().unwrap()));
            assert!(reports.len() < 10, "{reports:?}");
        }
        reports
    }

    /// The user comes back to the window. Returns whether there is something to save.
    fn look(&mut self) -> bool {
        let taken = self.session.take_in_job().unwrap().run().unwrap();
        if let Some(taken) = taken {
            self.session.saved(taken);
        }
        !self.session.is_saved()
    }

    fn versions(&self, title: &str) -> Vec<String> {
        let entries = &self.session.database().unwrap().root.entries;
        let entry = entries
            .iter()
            .find(|it| it.current.title() == title)
            .unwrap();
        let versions = entry.earlier_versions().iter().chain([&entry.current]);
        versions
            .map(|version| version.text("UserName").to_owned())
            .collect()
    }
}

fn titles_of(session: &Session) -> BTreeSet<String> {
    let root = &session.database().unwrap().root;
    let groups = root.groups.iter().flat_map(|group| &group.entries);
    let entries = root.entries.iter().chain(groups);
    entries
        .map(|entry| entry.current.title().to_owned())
        .collect()
}

/// So that two changes of the same entry are not of the same second.
fn wait_a_second() {
    thread::sleep(Duration::from_millis(1100));
}

fn nothing_is_written_without_need(other: &Other) {
    let mut place = Place::new();
    place.add("Mail");
    place.add("Bank");
    place.save_all();
    for round in 0..3 {
        wait_a_second();
        other.add(&place.path, &format!("Foreign {round}"));
        other.change(&place.path, "Mail", &format!("foreign {round}"));
        other.change(&place.path, "Foreign 0", &format!("foreign {round}"));
        if round == 2 {
            other.remove(&place.path, "Bank");
        }
        let written = fs::read(&place.path).unwrap();
        assert!(!place.look(), "round {round}: something to save");
        assert!(titles_of(&place.session).contains(&format!("Foreign {round}")));
        let user = place.versions("Mail").pop().unwrap();
        assert_eq!(user, format!("foreign {round}"));
        assert!(place.save_all().is_empty());
        assert!(fs::read(&place.path).unwrap() == written);
        assert!(!place.look());
    }
    // The file that everybody knows can be moved elsewhere.
    let to = place.folder.path().join("moved.kdbx");
    let job = place.session.relocate_job(to.clone(), &Config::default());
    let paths = AppPaths {
        config: place.folder.path().join("config"),
        data: place.folder.path().join("data"),
        documents: None,
    };
    let done = job.unwrap().unwrap().run_in(&paths).unwrap();
    assert!(place.session.relocated(done).is_ok());
    assert_eq!(fs::read(&to).unwrap(), fs::read(&place.path).unwrap());
}

/// The history of an entry has as many versions as are allowed, and every new one pushes the
/// oldest one out. That one must not go back and forth.
fn a_full_history_comes_to_rest(other: &Other) {
    let mut place = Place::new();
    place.add("Mail");
    for number in 0..14 {
        // Each of them is a second later than the one before.
        place.change("Mail", &format!("own {number}"), 200 - number);
    }
    place.save_all();
    for round in 0..3 {
        wait_a_second();
        other.change(&place.path, "Mail", &format!("foreign {round}"));
        let written = fs::read(&place.path).unwrap();
        assert!(!place.look(), "round {round}: {:?}", place.versions("Mail"));
        assert!(fs::read(&place.path).unwrap() == written);
        wait_a_second();
        place.change("Mail", &format!("own again {round}"), 0);
        assert_eq!(place.save_all(), [SaveReport::Done]);
        assert!(!place.look());
        let versions = place.versions("Mail");
        assert!(
            versions.contains(&format!("foreign {round}")),
            "{versions:?}"
        );
    }
}

/// Both have something new each time. One more save is enough for it, and then it is quiet.
fn both_come_to_rest(other: &Other) {
    let mut place = Place::new();
    place.add("Mail");
    place.save_all();
    let mut expected = BTreeSet::from(["Mail".to_owned()]);
    for round in 0..3 {
        let titles = ["own", "foreign"].map(|whose| format!("{whose} {round}"));
        place.add(&titles[0]);
        other.add(&place.path, &titles[1]);
        expected.extend(titles);
        let news = SaveReport::Merged { has_news: true };
        assert_eq!(place.save_all(), [news, SaveReport::Done]);
        assert!(!place.look());
        assert_eq!(titles_of(&place.session), expected);
        // And a look is enough for somebody else who opens it.
        let mut again = Session::new(place.path.clone());
        let job = again.unlock_job(credentials(), Confirmed::nothing());
        again.unlocked(job.run(&NoControl).unwrap());
        assert_eq!(titles_of(&again), expected);
    }
    assert_eq!(place.folder.names(), ["example.kdbx"]);
}

fn all(other: Option<&Other>) {
    if let Some(other) = other {
        nothing_is_written_without_need(other);
        a_full_history_comes_to_rest(other);
        both_come_to_rest(other);
    }
}

#[test]
fn with_another_program() {
    all(Other::cli().as_ref());
}

#[test]
fn with_the_original() {
    all(Other::original().as_ref());
}
