//! Other programs work with a file of version 3.1 that is open here (KDBX-02, DB-09). One
//! of them leaves it in this version, the original makes it one of version 4 with its first
//! save.
//!
//! Without these programs the tests say so and pass, see
//! [`keemesh_platform::testing::skip`].

use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use keemesh_core::{
    crypto::NoControl,
    edit,
    kdbx::{Confirmed, Limits, LockedFile},
    model::{Database, Time},
    secret::SecretText,
};
use keemesh_platform::testing::{TestFolder, skip};
use keemesh_service::{Conversion, Credentials, Error, ReadOnly, SaveReport, Session};

const OLD: &[u8] = include_bytes!("../../../tests/corpus/files/kdbx31-password.kdbx");
const PASSWORD: &str = "Invented corpus passphrase ä€ 1";
/// The entry in it.
const SHOP: &str = "Example Shop";

fn version_of(path: &Path) -> u16 {
    let data = fs::read(path).unwrap();
    let file = LockedFile::read(&data, &Limits::DESKTOP).unwrap();
    file.header().version().major
}

/// An open database whose file is of version 3.1. Nobody has agreed to anything.
fn old() -> (TestFolder, PathBuf, Session) {
    let folder = TestFolder::new();
    let path = folder.path().join("example.kdbx");
    fs::write(&path, OLD).unwrap();
    let session = open(&path);
    assert_eq!(session.read_only(), Some(ReadOnly::OldFormat));
    (folder, path, session)
}

fn open(path: &Path) -> Session {
    let mut session = Session::new(path.to_owned());
    let credentials = Credentials {
        password: Some(SecretText::from(PASSWORD.to_owned())),
        key_file: None,
    };
    let job = session.unlock_job(credentials, Confirmed::nothing());
    assert!(session.unlocked(job.run(&NoControl).unwrap()));
    session
}

fn add(session: &mut Session, title: &str) -> Result<(), Error> {
    let add = |database: &mut Database, now: Time| {
        let mut version = edit::new_entry(database)?;
        version.set_field("Title", title.into(), false);
        edit::add_entry(database, database.root.uuid, version, now)
    };
    session.change(add).map(|_| ())
}

fn take_in(session: &mut Session) {
    let taken = session.take_in_job().unwrap().run().unwrap();
    session.saved(taken.expect("another program has changed the file"));
}

fn save(session: &mut Session) -> Result<SaveReport, Error> {
    let job = session.save_job().unwrap().expect("something to save");
    job.run().map(|saved| session.saved(saved))
}

fn titles_of(session: &Session) -> BTreeSet<&str> {
    let entries = session.database().unwrap().root.entries.iter();
    entries.map(|entry| entry.current.title()).collect()
}

#[test]
fn a_program_that_keeps_the_old_format() {
    let found = Command::new("keepassxc-cli").arg("--version").output();
    if !found.is_ok_and(|output| output.status.success()) {
        skip("keepassxc-cli", "not installed");
        return;
    }
    let home = TestFolder::new();
    let add_there = |path: &Path, title: &str| {
        let mut command = Command::new("keepassxc-cli");
        command.env("HOME", home.path()).env("LC_ALL", "C.UTF-8");
        for name in ["XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"] {
            command.env(name, home.path());
        }
        command.args(["add", "--quiet"]).arg(path).arg(title);
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = command.spawn().unwrap();
        writeln!(child.stdin.take().unwrap(), "{PASSWORD}").unwrap();
        assert!(child.wait_with_output().unwrap().status.success());
    };

    let (folder, path, mut session) = old();
    add_there(&path, "Foreign 1");
    assert_eq!(version_of(&path), 3);
    let written = fs::read(&path).unwrap();
    take_in(&mut session);
    assert_eq!(titles_of(&session), BTreeSet::from([SHOP, "Foreign 1"]));
    assert_eq!(session.conversion(), Some(Conversion::Open));
    assert_eq!(add(&mut session, "Own"), Err(Error::ReadOnly));
    assert!(fs::read(&path).unwrap() == written);

    session.allow_conversion();
    add(&mut session, "Own").unwrap();
    add_there(&path, "Foreign 2");
    assert_eq!(version_of(&path), 3);
    let news = SaveReport::Merged { has_news: true };
    assert_eq!(save(&mut session), Ok(news));
    assert_eq!(save(&mut session), Ok(SaveReport::Done));
    assert_eq!(version_of(&path), 4);

    // It stays what it is now, for whoever opens it.
    add_there(&path, "Foreign 3");
    assert_eq!(version_of(&path), 4);
    let again = open(&path);
    assert_eq!(again.conversion(), None);
    let all = [SHOP, "Foreign 1", "Foreign 2", "Foreign 3", "Own"];
    assert_eq!(titles_of(&again), BTreeSet::from(all));
    assert_eq!(folder.names(), ["example.kdbx"]);
}

/// Then there is nothing to ask about any more.
#[test]
fn the_original_converts_the_file_itself() {
    let Some(original) = std::env::var_os("KEEMESH_KPSCRIPT") else {
        skip("KPScript", "KEEMESH_KPSCRIPT is not set");
        return;
    };
    let (_folder, path, mut session) = old();
    session.refuse_conversion();
    let mut command = Command::new(original);
    command.arg("-c:AddEntry").arg(&path);
    command.arg(format!("-pw:{PASSWORD}")).arg("-Title:Foreign");
    let output = command.output().unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(text.contains("OK:"), "{text}");
    assert_eq!(version_of(&path), 4);

    take_in(&mut session);
    assert_eq!((session.read_only(), session.conversion()), (None, None));
    add(&mut session, "Own").unwrap();
    assert_eq!(save(&mut session), Ok(SaveReport::Done));
    let all = BTreeSet::from([SHOP, "Foreign", "Own"]);
    assert_eq!(titles_of(&open(&path)), all);
}
