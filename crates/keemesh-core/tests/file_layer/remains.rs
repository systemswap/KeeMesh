//! No secret stays in memory after a database is closed (KDBX-08, SEC-45).
//!
//! A second process opens, uses, saves and closes a database, or fails to do
//! so, and then waits. Its memory is searched from outside: the heap, its
//! stack and the stacks of threads that have ended. Only an optimised build
//! says something about the program that is shipped:
//!
//! ```text
//! cargo test --release -p keemesh-core --test file_layer -- --ignored --nocapture remains
//! ```

use std::{
    collections::HashMap,
    fs::{self, File},
    io::{BufRead, BufReader, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use aes::{Aes256Dec, Aes256Enc};
use keemesh_core::{
    crypto::{Cipher, NoControl},
    edit, file, generator,
    kdbx::{Attachment, Confirmed, Limits, LockedFile, Settings},
    key::{CompositeKey, KeyComponent, KeyFile, PasswordKey},
    model::{Database, Time},
    refs, search,
    secret::{SecretBytes, SecretText},
    totp,
};
use sha2::{Digest, Sha256, Sha512};
use twofish::{Twofish, cipher::KeyInit};

use crate::forge::{self, Forge, Item};

const TASK: &str = "KEEMESH_REMAINS_TASK";
const FILE: &str = "KEEMESH_REMAINS_FILE";
/// What the second process says when everything is released.
const CLOSED: &str = "everything is closed";

// Everything here is invented.
const PASSWORD: &str = "Jq7-Kestrel-19-Xu-Quagga";
const TITLE: &str = "Vb3 title with a Tapir";
const NOTES: &str = "Rk8 notes: the Ibex is not to be seen by others";
const OLD_PASSWORD: &str = "Hw5+Marmot+82+Ly+Numbat";
const NEW_PASSWORD: &str = "Zd6=Osprey=47=Pc=Wombat";
const OTP: &str = "KVRDMILZKEZCG3KXHFPWWRJUEVYFENZG";
const OTP_BYTES: &[u8] = b"Ub6!yQ2#mW9_kE4%pR7&";
const ATTACHMENT: &[u8] = b"Tm4 file with a Lynx in it, long enough to be found";

fn at(second: i64) -> Time {
    Time::from_unix(1_790_000_000 + second).unwrap()
}

fn composite(password: &SecretText) -> CompositeKey {
    CompositeKey::new(vec![Box::new(PasswordKey::new(password))]).unwrap()
}

/// A small database: it fits into the window of the compressor as a whole.
/// With an attachment of `filling` bytes more it does not, and is large enough
/// for several threads.
fn database(filling: usize) -> Database {
    let mut database = edit::new_database("example", "Top", at(0)).unwrap();
    let mut version = edit::new_entry(&database).unwrap();
    version.set_field("Title", TITLE.into(), false);
    version.set_field("Password", OLD_PASSWORD.into(), true);
    version.set_field("Notes", NOTES.into(), false);
    let address = format!("otpauth://totp/Example:somebody?secret={OTP}&issuer=Example");
    version.set_field("otp", address.as_str().into(), true);
    let attachment = SecretBytes::from(ATTACHMENT.to_vec());
    version.set_attachment("a.txt", Attachment::new(attachment, true));
    if filling > 0 {
        let filling = SecretBytes::from(noise(filling));
        version.set_attachment("b.bin", Attachment::new(filling, true));
    }
    let root = database.root.uuid;
    edit::add_entry(&mut database, root, version, at(1)).unwrap();
    database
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

fn locked(cipher: Cipher, kdf: &[Item], filling: usize) -> Vec<u8> {
    // The settings come from a file that has them.
    let forge = Forge {
        kdf: kdf.to_vec(),
        ..Forge::default()
    };
    let empty = "<KeePassFile><Meta/><Root><Group/></Root></KeePassFile>";
    let data = forge.file(empty, PASSWORD);
    let limits = &Limits::DESKTOP;
    let key = composite(&SecretText::from(PASSWORD.to_owned()));
    let locked = LockedFile::read(&data, limits).unwrap();
    let opened = locked.unlock(&key, &Confirmed::nothing(), &NoControl);
    let (opened, key) = opened.unwrap();
    let mut settings: Settings = opened.settings;
    settings.cipher = cipher;
    file::save(&database(filling), &settings, &key, limits).unwrap()
}

// The second process.

/// Reads without a buffer that would keep what was read.
fn input() -> File {
    File::open("/proc/self/fd/0").unwrap()
}

fn received(input: &mut File) -> SecretText {
    let mut length = [0];
    input.read_exact(&mut length).unwrap();
    let mut text = SecretBytes::from(vec![0; length[0].into()]);
    input.read_exact(text.expose_mut()).unwrap();
    SecretText::from_utf8(text).unwrap()
}

fn use_and_save(path: &Path, password: &SecretText, new_password: &SecretText) {
    let limits = &Limits::DESKTOP;
    let data = fs::read(path).unwrap();
    let locked = LockedFile::read(&data, limits).unwrap();
    let key = composite(password);
    let key = locked.derive_key(&key, &Confirmed::nothing(), &NoControl);
    let key = key.unwrap();
    let Ok(opened) = file::open(&locked, &key, limits) else {
        return;
    };
    let mut database = opened.database;
    let entry = database.root.entries[0].uuid();
    let query = search::Query::parse("somebody").unwrap();
    search::search(&database, &query, &[]).unwrap();
    for name in ["Title", "Password", "Notes"] {
        refs::resolve_field(&database, &database.root.entries[0], name).unwrap();
    }
    for stored in totp::stored(&database.root.entries[0].current).unwrap() {
        stored.setup.unwrap().codes(at(0)).unwrap();
    }
    let mut version = database.root.entries[0].current.clone();
    version.set_field("Password", new_password.expose().into(), true);
    edit::change_entry(&mut database, entry, version, at(9)).unwrap();
    let saved = file::save(&database, &opened.settings, &key, limits).unwrap();
    fs::write(path, saved).unwrap();
}

fn create(path: &Path, password: &SecretText) {
    let (content, key_file) = KeyFile::create().unwrap();
    let parts: Vec<Box<dyn KeyComponent>> =
        vec![Box::new(PasswordKey::new(password)), Box::new(key_file)];
    let key = CompositeKey::new(parts).unwrap();
    let mut settings = Settings::for_new_database().unwrap();
    let key = settings.renew_key(&key, &NoControl).unwrap();
    let mut database = edit::new_database("example", "Top", at(0)).unwrap();
    let mut version = edit::new_entry(&database).unwrap();
    let password = generator::generate(&generator::Settings::default()).unwrap();
    version.set_field("Password", password.into(), true);
    let root = database.root.uuid;
    edit::add_entry(&mut database, root, version, at(1)).unwrap();
    file::save(&database, &settings, &key, &Limits::DESKTOP).unwrap();
    // The other process has to know what to look for.
    fs::write(path, content.expose()).unwrap();
}

/// Leaves the password where the other test has to find it.
fn leave(password: &SecretText, place: &str) {
    let secret = password.expose().as_bytes();
    if place == "heap" {
        std::hint::black_box(secret.to_vec());
    } else {
        std::thread::scope(|scope| {
            scope.spawn(|| {
                // Deep enough not to be covered when the thread ends.
                let mut copy = [0; 8192];
                copy[..secret.len()].copy_from_slice(secret);
                std::hint::black_box(&mut copy);
            });
        });
    }
}

#[test]
#[ignore = "started by another test"]
fn remains_of_one_task() {
    let Ok(task) = std::env::var(TASK) else {
        return;
    };
    let path = PathBuf::from(std::env::var(FILE).unwrap());
    let mut input = input();
    let password = received(&mut input);
    let new_password = received(&mut input);
    // As in a program that runs for a while: the C library keeps larger pieces
    // of memory only after one of them was released.
    std::hint::black_box(vec![1_u8; 4 << 20]);
    match task.as_str() {
        "use" => use_and_save(&path, &password, &new_password),
        "create" => create(&path, &password),
        place => leave(&password, place),
    }
    drop((password, new_password));
    println!("\n{CLOSED}");
    // Until the other process has seen enough.
    let _ = input.read(&mut [0]);
}

// The search.

/// The bytes of a value as they are in memory.
fn bytes_of<T>(value: &T) -> Vec<u8> {
    let mut bytes = vec![0; size_of::<T>()];
    let place = (&raw const *value).addr();
    let mut memory = File::open("/proc/self/mem").unwrap();
    memory
        .seek(SeekFrom::Start(place.try_into().unwrap()))
        .unwrap();
    memory.read_exact(&mut bytes).unwrap();
    bytes
}

/// Pieces of eight bytes of everything that must not be found.
#[derive(Default)]
struct Wanted(HashMap<[u8; 8], &'static str>);

impl Wanted {
    fn add(&mut self, name: &'static str, secret: &[u8]) {
        for piece in secret.array_windows::<8>() {
            let mut bytes = piece.to_vec();
            bytes.sort_unstable();
            bytes.dedup();
            // Pieces like eight zeros are everywhere.
            if bytes.len() > 4 {
                self.0.insert(*piece, name);
            }
        }
    }

    /// The keys and the content of a file of KDBX 4.
    fn add_file(&mut self, data: &[u8]) {
        let file = forge::read(data, PASSWORD);
        let composite = forge::composite(PASSWORD);
        let kdf = forge::read_dictionary(file.outer_field(11));
        let derived = forge::derive(&composite, &kdf);
        let seed = file.outer_field(4);
        let inner_key = file.inner_field(2);
        self.add("composite key", &composite);
        self.add("derived key", &derived);
        let key = Sha256::digest([seed, &derived].concat());
        self.add("key of the cipher", &key);
        // They are enough to decrypt the file.
        self.add("round keys of Twofish", &bytes_of(&Twofish::new(&key)));
        self.add("round keys of AES", &bytes_of(&Aes256Enc::new(&key)));
        self.add("round keys of AES", &bytes_of(&Aes256Dec::new(&key)));
        let hmac_key = Sha512::digest([seed, &derived, &[1]].concat());
        self.add("key of the HMACs", &hmac_key);
        self.add("key of the protected values", inner_key);
        self.add("its hash", &Sha512::digest(inner_key));
        // The unpacker keeps the last eight bytes for a while. They are only a
        // checksum and the length.
        let content = file.packed.len().saturating_sub(8);
        self.add("packed payload", &file.packed[..content]);
    }

    /// Searches everything that a process can write to.
    fn found_in(&self, process: u32) -> Vec<String> {
        let maps = fs::read_to_string(format!("/proc/{process}/maps")).unwrap();
        let mut memory = File::open(format!("/proc/{process}/mem"))
            .expect("the system lets a process read the memory of its children");
        let mut found = Vec::new();
        for line in maps.lines().filter(|line| line.contains(" rw")) {
            let (range, rest) = line.split_once(' ').unwrap();
            let (start, end) = range.split_once('-').unwrap();
            let start = u64::from_str_radix(start, 16).unwrap();
            let end = u64::from_str_radix(end, 16).unwrap();
            let mut data = vec![0; usize::try_from(end - start).unwrap()];
            memory.seek(SeekFrom::Start(start)).unwrap();
            if memory.read_exact(&mut data).is_err() {
                continue;
            }
            for piece in data.array_windows::<8>() {
                if let Some(name) = self.0.get(piece) {
                    let place = rest
                        .split_whitespace()
                        .nth(4)
                        .unwrap_or("a region without a name");
                    found.push(format!("{name} in {place}"));
                }
            }
        }
        found.sort();
        found.dedup();
        found
    }
}

/// Runs a task in a second process and searches it when it is done.
fn remains(
    task: &str,
    path: &Path,
    password: &str,
    wanted: impl FnOnce() -> Wanted,
) -> Vec<String> {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "remains::remains_of_one_task"])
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
    let is_closed = output.by_ref().lines().any(|line| line.unwrap() == CLOSED);
    assert!(is_closed, "{task} has ended early");
    let found = wanted().found_in(child.id());
    drop(input);
    child.wait().unwrap();
    found
}

fn always() -> Wanted {
    let mut wanted = Wanted::default();
    wanted.add("master password", PASSWORD.as_bytes());
    wanted.add("its hash", &Sha256::digest(PASSWORD));
    for secret in [OLD_PASSWORD, NEW_PASSWORD, TITLE, NOTES, OTP] {
        wanted.add("text of an entry", secret.as_bytes());
    }
    wanted.add("secret of the codes", OTP_BYTES);
    wanted.add("attachment", ATTACHMENT);
    wanted
}

#[test]
#[ignore = "needs an optimised build and Linux"]
fn remains_in_memory() {
    let folder = std::env::temp_dir().join(format!("keemesh-remains-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("example.kdbx");

    // The search has to find what is there.
    for place in ["heap", "stack of a thread"] {
        let found = remains(place, &path, PASSWORD, always);
        assert!(!found.is_empty(), "nothing found: {place}");
    }

    let argon2 =
        |passes, lanes| forge::kdf_argon2(forge::KDF_ARGON2ID, 1 << 20, passes, lanes, 0x13);
    let cases = [
        ("AES and Argon2", Cipher::Aes256, argon2(2, 2), 0),
        ("one pass and one lane", Cipher::ChaCha20, argon2(1, 1), 0),
        (
            "AES-KDF",
            Cipher::Twofish,
            forge::kdf_aes(forge::KDF_AES, 1000),
            0,
        ),
        // Every 64 KiB of this one are decrypted by another thread.
        (
            "several threads",
            Cipher::Twofish,
            forge::kdf_aes(forge::KDF_AES, 1000),
            400_000,
        ),
    ];
    let mut all = Vec::new();
    let mut note = |case: &str, found: Vec<String>| {
        all.extend(found.iter().map(|found| format!("{case}: {found}")));
    };
    for (name, cipher, kdf, filling) in cases {
        let before = locked(cipher, &kdf, filling);
        let run = |data: &[u8], password: &str| {
            fs::write(&path, data).unwrap();
            remains("use", &path, password, || {
                let mut wanted = always();
                wanted.add_file(&before);
                let after = fs::read(&path).unwrap();
                if after != data {
                    wanted.add_file(&after);
                }
                wanted
            })
        };
        note(name, run(&before, PASSWORD));
        assert_ne!(fs::read(&path).unwrap(), before, "{name}: not saved");
        // Everything is decrypted and unpacked before the end is missing.
        let content = forge::read(&before, PASSWORD);
        let document = &content.xml[..content.xml.len() - 20];
        let damaged = Forge {
            cipher: cipher.id(),
            kdf,
            ..Forge::default()
        };
        let damaged = damaged.file_from_parts(&content.inner, document, PASSWORD);
        note(&format!("{name}, a damaged file"), run(&damaged, PASSWORD));
        let wrong = &PASSWORD[..PASSWORD.len() - 1];
        note(&format!("{name}, a wrong password"), run(&before, wrong));
    }

    let found = remains("create", &path, PASSWORD, || {
        let mut wanted = always();
        let content = fs::read_to_string(&path).unwrap();
        let key = content.split_once("<Data").unwrap().1;
        let key = key.split_once('>').unwrap().1.split_once('<').unwrap().0;
        let digits: String = key.split_whitespace().collect();
        let bytes = (0..32).map(|i| u8::from_str_radix(&digits[2 * i..2 * i + 2], 16).unwrap());
        wanted.add("key of the key file", &bytes.collect::<Vec<u8>>());
        wanted.add("text of the key file", key.trim().as_bytes());
        wanted
    });
    note("a new database", found);
    fs::remove_dir_all(&folder).unwrap();
    assert!(all.is_empty(), "{all:#?}");
}
