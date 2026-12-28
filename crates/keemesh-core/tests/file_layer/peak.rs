//! How much memory opening and saving takes at most (KDBX-07).
//!
//! A second process does the work, so that no other test counts. The peak is
//! the one that the system reports. Only an optimised build is fast enough:
//!
//! ```text
//! cargo test --release -p keemesh-core --test file_layer -- --ignored --nocapture peak
//! ```

use std::{fs, hint::black_box, process::Command};

use keemesh_core::{
    crypto::{Cipher, NoControl},
    edit, file,
    kdbx::{Attachment, Compression, Confirmed, Limits, LockedFile, Settings},
    key::{CompositeKey, PasswordKey},
    model::{Database, Time},
    secret::{SecretBytes, SecretText},
};

use crate::forge::Forge;

const TASK: &str = "KEEMESH_PEAK_TASK";
const MIB: usize = 1 << 20;

/// A little more than a power of two: a buffer that doubles is only half full.
const SIZE: usize = 66;

/// Memory in MiB: what is used now or was at most, by its name in the report
/// of the system.
fn memory(name: &str) -> usize {
    let status = fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find_map(|line| line.strip_prefix(name));
    let number = line.unwrap().trim_start_matches(':').trim();
    let number = number.trim_end_matches(" kB").parse::<usize>().unwrap();
    number / 1024
}

/// What `work` takes at most, beyond what was used at the start of the
/// process, in hundredths of the content.
fn peak<T>(name: &str, before: usize, work: impl FnOnce() -> T) -> (T, usize) {
    // The highest value starts again at the present one.
    fs::write("/proc/self/clear_refs", "5").unwrap();
    let result = work();
    let used = memory("VmHWM") - before;
    println!("{name}: {used} MiB for {SIZE} MiB");
    (result, used * 100 / SIZE)
}

/// Bytes that cannot be packed.
fn noise(len: usize) -> Vec<u8> {
    let mut state = 1_u64;
    let next = |_| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state.to_le_bytes()
    };
    (0..len.div_ceil(8)).flat_map(next).collect()
}

fn database(kind: &str) -> Database {
    let at = Time::from_unix(1_790_000_000).unwrap();
    let mut database = edit::new_database("example", "Top", at).unwrap();
    let mut version = edit::new_entry(&database).unwrap();
    if kind == "attachment" {
        let content = SecretBytes::from(noise(SIZE * MIB));
        version.set_attachment("a.bin", Attachment::new(content, true));
    } else {
        let notes = "Some words. ".repeat(SIZE * MIB / 12);
        version.set_field("Notes", notes.as_str().into(), false);
    }
    let root = database.root.uuid;
    edit::add_entry(&mut database, root, version, at).unwrap();
    database
}

fn composite() -> CompositeKey {
    let password = SecretText::from("invented words".to_owned());
    CompositeKey::new(vec![Box::new(PasswordKey::new(&password))]).unwrap()
}

/// Settings with a key derivation that takes no memory.
fn settings() -> Settings {
    let empty = "<KeePassFile><Meta/><Root><Group/></Root></KeePassFile>";
    let data = Forge::default().file(empty, "invented words");
    let locked = LockedFile::read(&data, &Limits::DESKTOP).unwrap();
    let opened = locked.unlock(&composite(), &Confirmed::nothing(), &NoControl);
    let mut settings = opened.unwrap().0.settings;
    settings.cipher = Cipher::ChaCha20;
    settings
}

/// The second process.
fn work(task: &str) {
    let (kind, packed) = task.split_once(' ').unwrap();
    let limits = &Limits::DESKTOP;
    let mut settings = settings();
    settings.compression = if packed == "packed" {
        Compression::GZip
    } else {
        Compression::None
    };
    let key = settings.renew_key(&composite(), &NoControl).unwrap();
    let start = memory("VmRSS");
    let database = database(kind);
    let (data, saving) = peak("saving", start, || {
        file::save(&database, &settings, &key, limits).unwrap()
    });
    drop(database);
    let start = memory("VmRSS") - data.len() / MIB;
    let locked = LockedFile::read(&data, limits).unwrap();
    let (opened, opening) = peak("opening", start, || {
        file::open(&locked, &key, limits).unwrap()
    });
    black_box(opened);
    // For an attachment that is the database, the new file and the same one
    // decrypted. A text is in the document as well, and the proof reads the
    // whole document into a second database.
    let (for_saving, for_opening) = match (kind, packed) {
        ("attachment", _) => (320, 320),
        (_, "packed") => (520, 320),
        _ => (620, 460),
    };
    assert!(saving <= for_saving, "saving: {saving} %");
    assert!(opening <= for_opening, "opening: {opening} %");
}

#[test]
#[ignore = "takes long without optimisation, and is started by name"]
fn memory_of_opening_and_saving() {
    if let Ok(task) = std::env::var(TASK) {
        work(&task);
        return;
    }
    let mut failed = Vec::new();
    for task in [
        "attachment packed",
        "attachment plain",
        "text packed",
        "text plain",
    ] {
        println!("{task}");
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.args(["--ignored", "--exact", "--nocapture"]);
        command.arg("peak::memory_of_opening_and_saving");
        if !command.env(TASK, task).status().unwrap().success() {
            failed.push(task);
        }
    }
    assert!(failed.is_empty(), "{failed:?}");
}
