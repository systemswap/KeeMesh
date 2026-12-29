//! No secret stays in memory after a database is locked (SEC-03, SEC-45).
//!
//! A second process opens, changes, saves, syncs and locks a database the way
//! the window does, with every job in a thread of its own, and then waits. Its
//! memory is searched from outside for the master password and the content.
//! The tests of `keemesh-core` do the same for the derived keys. Only an
//! optimised build says something about the program that is shipped:
//!
//! ```text
//! cargo test --release -p keemesh-service --test remains -- --ignored
//! ```

#![cfg(target_os = "linux")]

use std::{
    collections::HashMap,
    env,
    fs::{self, File},
    io::{BufRead, BufReader, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, mpsc},
    thread,
};

use keemesh_core::{
    edit,
    kdbx::Confirmed,
    model::Database,
    secret::{SecretBytes, SecretText},
};
use keemesh_platform::testing::{MemorySecrets, TestFolder};
use keemesh_service::{
    CreateJob, Credentials, JobControl, Session,
    config::Config,
    sync::{NoRules, SessionOwner, SignIns, SyncRequest, TargetPlace, Visit},
};
use sha2::{Digest, Sha256};

const TASK: &str = "KEEMESH_REMAINS_TASK";
const FILE: &str = "KEEMESH_REMAINS_FILE";
/// What the second process says when everything is released.
const LOCKED: &str = "everything is locked";

// Everything here is invented.
const PASSWORD: &str = "Jq7-Kestrel-19-Xu-Quagga";
const TITLE: &str = "Vb3 title with a Tapir";
const NOTES: &str = "Rk8 notes: the Ibex is not to be seen by others";
const OLD_PASSWORD: &str = "Hw5+Marmot+82+Ly+Numbat";
const NEW_PASSWORD: &str = "Zd6=Osprey=47=Pc=Wombat";

fn credentials(password: SecretText) -> Credentials {
    Credentials {
        password: Some(password),
        key_file: None,
    }
}

fn create(path: &Path) {
    let job = CreateJob {
        path: path.to_owned(),
        name: "Example".into(),
        credentials: credentials(SecretText::from(PASSWORD.to_owned())),
    };
    let mut session = Session::new(path.to_owned());
    session.unlocked(job.run(&JobControl::default()).unwrap());
    add_entry(&mut session);
}

/// Another device has the same entry once more. Its file is the target.
fn create_target(path: &Path) {
    let target = target_of(path);
    fs::copy(path, &target).unwrap();
    let mut session = Session::new(target);
    let password = SecretText::from(PASSWORD.to_owned());
    let job = session.unlock_job(credentials(password), Confirmed::nothing());
    session.unlocked(job.run(&JobControl::default()).unwrap());
    add_entry(&mut session);
}

fn target_of(path: &Path) -> PathBuf {
    path.with_file_name("target.kdbx")
}

fn add_entry(session: &mut Session) {
    let add = |database: &mut Database, now| {
        let mut version = edit::new_entry(database)?;
        version.set_field("Title", TITLE.into(), false);
        version.set_field("Password", OLD_PASSWORD.into(), true);
        version.set_field("Notes", NOTES.into(), false);
        edit::add_entry(database, database.root.uuid, version, now)
    };
    session.change(add).unwrap();
    session.save_job().unwrap().unwrap().run().unwrap();
}

// The second process.

fn received(input: &mut File) -> SecretText {
    let mut length = [0];
    input.read_exact(&mut length).unwrap();
    let mut text = SecretBytes::from(vec![0; length[0].into()]);
    input.read_exact(text.expose_mut()).unwrap();
    SecretText::from_utf8(text).unwrap()
}

/// Hands the visits of a sync to the thread with the session.
struct Owner(mpsc::Sender<Visit>);

impl SessionOwner for Owner {
    fn receive(&self, visit: Visit) {
        let _ = self.0.send(visit);
    }
}

/// Takes over what another device has entered.
fn sync(session: &mut Session) {
    let path = session.path().to_owned();
    let mut config = Config::default();
    let target = TargetPlace::LocalPath(target_of(&path));
    config.add_target(&path, target).unwrap();
    let request = SyncRequest {
        targets: config.sync_targets(session),
        rules: Arc::new(NoRules),
        sign_ins: Arc::new(SignIns::new(Arc::new(MemorySecrets::default()))),
        is_by_hand: false,
        confirmed: Confirmed::nothing(),
        may_convert: false,
    };
    let job = session.sync_job(request).unwrap().unwrap();
    let (sender, visits) = mpsc::channel();
    let running = thread::spawn(move || job.run(&Owner(sender)));
    for visit in visits {
        session.receive(visit);
    }
    let result = session.synced(running.join().unwrap()).unwrap();
    assert_eq!(result.targets[0].state.code(), "synced");
    assert_eq!(session.database().unwrap().entries().count(), 2);
}

/// Opens, changes, saves and ends the session.
fn use_session(task: &str, path: PathBuf, password: SecretText, new_password: &SecretText) {
    let mut session = Session::new(path);
    let again = (task == "hide").then(|| SecretText::from(password.expose().to_owned()));
    let job = session.unlock_job(credentials(password), Confirmed::nothing());
    let opened = thread::spawn(move || job.run(&JobControl::default()));
    let Ok(opened) = opened.join().unwrap() else {
        assert_eq!(task, "wrong password");
        return;
    };
    assert!(session.unlocked(opened));
    let change = |database: &mut Database, now| {
        let entry = database.root.entries[0].uuid();
        let mut version = database.root.entries[0].current.clone();
        version.set_field("Password", new_password.expose().into(), true);
        edit::change_entry(database, entry, version, now)?;
        Ok(entry)
    };
    // One that fails and is taken back, and one that stays.
    let fail = |database: &mut Database, now| {
        change(database, now)?;
        Err::<(), _>(keemesh_core::Error::NoKey)
    };
    session.change(fail).unwrap_err();
    session.change(change).unwrap();
    if task == "discard" {
        return session.discard();
    }
    if let Some(password) = again {
        session.hide();
        let job = session.reveal_job(credentials(password)).unwrap();
        let revealed = thread::spawn(move || job.run(&JobControl::default()));
        assert!(session.revealed(revealed.join().unwrap().unwrap()));
        session.hide();
    }
    let job = session.save_job().unwrap().unwrap();
    let saved = thread::spawn(move || job.run()).join().unwrap().unwrap();
    session.saved(saved);
    if task == "sync" {
        sync(&mut session);
    }
    if task == "stay open" {
        // The search has to find what is there.
        std::mem::forget(session);
    } else {
        session.lock().unwrap();
    }
}

#[test]
#[ignore = "started by another test"]
fn remains_of_one_task() {
    let Ok(task) = env::var(TASK) else {
        return;
    };
    // Without a buffer that would keep what was read.
    let mut input = File::open("/proc/self/fd/0").unwrap();
    let password = received(&mut input);
    let new_password = received(&mut input);
    // As in a program that runs for a while: the C library keeps larger pieces
    // of memory only after one of them was released.
    std::hint::black_box(vec![1_u8; 4 << 20]);
    use_session(
        &task,
        env::var_os(FILE).unwrap().into(),
        password,
        &new_password,
    );
    drop(new_password);
    // Not through a macro: the lint against output knows only those.
    writeln!(std::io::stdout(), "\n{LOCKED}").unwrap();
    // Until the other process has seen enough.
    let _ = input.read(&mut [0]);
}

// The search.

/// Pieces of eight bytes of everything that must not be found.
fn wanted() -> HashMap<[u8; 8], &'static str> {
    let hash = Sha256::digest(PASSWORD);
    let secrets: [(&str, &[u8]); 6] = [
        ("master password", PASSWORD.as_bytes()),
        ("its hash", &hash),
        ("title", TITLE.as_bytes()),
        ("notes", NOTES.as_bytes()),
        ("old password", OLD_PASSWORD.as_bytes()),
        ("new password", NEW_PASSWORD.as_bytes()),
    ];
    let pieces = secrets
        .into_iter()
        .flat_map(|(name, secret)| secret.array_windows::<8>().map(move |piece| (*piece, name)));
    pieces.collect()
}

/// Searches everything that a process can write to.
fn found_in(process: u32) -> Vec<String> {
    let wanted = wanted();
    let maps = fs::read_to_string(format!("/proc/{process}/maps")).unwrap();
    let mut memory = File::open(format!("/proc/{process}/mem"))
        .expect("the system lets a process read the memory of its children");
    let mut found = Vec::new();
    for line in maps.lines().filter(|line| line.contains(" rw")) {
        let mut fields = line.split_whitespace();
        let (start, end) = fields.next().unwrap().split_once('-').unwrap();
        let [start, end] = [start, end].map(|text| u64::from_str_radix(text, 16).unwrap());
        let mut data = vec![0; usize::try_from(end - start).unwrap()];
        memory.seek(SeekFrom::Start(start)).unwrap();
        if memory.read_exact(&mut data).is_err() {
            continue;
        }
        let place = fields.nth(4).unwrap_or("a region without a name");
        let names = data
            .array_windows::<8>()
            .filter_map(|piece| wanted.get(piece));
        found.extend(names.map(|name| format!("{name} in {place}")));
    }
    found.sort();
    found.dedup();
    found
}

/// Runs a task in a second process and searches it when it is done.
fn remains(task: &str, path: &Path, password: &str) -> Vec<String> {
    let mut child = Command::new(env::current_exe().unwrap())
        .args(["--exact", "remains_of_one_task"])
        .args(["--ignored", "--nocapture", "--test-threads=1"])
        .env(TASK, task)
        .env(FILE, path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    for secret in [password, NEW_PASSWORD] {
        input
            .write_all(&[secret.len().try_into().unwrap()])
            .unwrap();
        input.write_all(secret.as_bytes()).unwrap();
    }
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let is_locked = output.by_ref().lines().any(|line| line.unwrap() == LOCKED);
    assert!(is_locked, "{task} has ended early");
    let found = found_in(child.id());
    drop(input);
    child.wait().unwrap();
    found
}

#[test]
#[ignore = "needs an optimised build"]
fn remains_after_locking() {
    let run = |task: &str, password: &str| {
        // A new file each time: the change has to be one.
        let folder = TestFolder::new();
        let path = folder.path().join("example.kdbx");
        create(&path);
        if task == "sync" {
            create_target(&path);
        }
        remains(task, &path, password)
    };
    let open = run("stay open", PASSWORD);
    assert!(open.len() >= 4, "too little found: {open:?}");
    let mut all = Vec::new();
    for (task, password) in [
        ("lock", PASSWORD),
        ("discard", PASSWORD),
        ("hide", PASSWORD),
        ("sync", PASSWORD),
        ("wrong password", &PASSWORD[..PASSWORD.len() - 1]),
    ] {
        let found = run(task, password);
        all.extend(found.into_iter().map(|found| format!("{task}: {found}")));
    }
    assert!(all.is_empty(), "{all:#?}");
}
