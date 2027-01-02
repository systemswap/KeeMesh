use std::{
    fs::{self, File},
    io::{Read, Write},
    path::PathBuf,
    time::Duration,
};

use windows::Win32::Security::DACL_SECURITY_INFORMATION;

use super::*;
use crate::{files::LockFile, testing::TestFolder};

/// Longer than a computer with much other work needs for anything here.
const LONG: Duration = Duration::from_secs(300);
/// The group of everybody, and with it somebody else than the user.
const EVERYBODY: &str = "S-1-1-0";

impl Environment {
    /// Pipes are in no folder.
    pub(crate) fn in_folder(_: &Path) -> Self {
        Self::of_system()
    }

    /// For whom the programs of this user are foreign.
    pub(crate) fn of_somebody_else(self) -> Self {
        Self {
            user: Some(EVERYBODY.to_owned()),
        }
    }
}

/// A configuration that is locked.
struct Place {
    _folder: TestFolder,
    environment: Environment,
    lock: PathBuf,
    _lock: LockFile,
}

impl Place {
    fn new() -> Self {
        let folder = TestFolder::new();
        let lock = folder.path().join("lock");
        Self {
            environment: Environment::of_system(),
            _lock: LockFile::lock(&lock).unwrap(),
            lock,
            _folder: folder,
        }
    }

    fn name(&self) -> String {
        name_for(&self.lock).unwrap()
    }

    /// Somebody connects and sends something.
    #[track_caller]
    fn is_reached(&self, visitors: &mut Visitors) {
        let here = self.environment.connect(&self.lock).unwrap();
        let there = visitors.next().unwrap().unwrap();
        here.until(Instant::now() + LONG)
            .write_all(b"text")
            .unwrap();
        let mut text = [0; 4];
        let mut source = there.until(Instant::now() + LONG);
        source.read_exact(&mut text).unwrap();
        assert_eq!(&text, b"text");
    }
}

#[test]
fn a_configuration_has_one_name_however_it_is_written() {
    let (place, other) = (Place::new(), Place::new());
    assert_ne!(place.name(), other.name());
    let detour = place.lock.parent().unwrap().join(".").join("LOCK");
    assert_eq!(name_for(&detour).unwrap(), place.name());
}

#[test]
fn nobody_else_has_rights_to_the_pipe() {
    let place = Place::new();
    let (_endpoint, visitors) = place.environment.listen(&place.lock).unwrap();
    let pipe = visitors.waiting.as_ref().unwrap();
    let user = own_user().unwrap();
    assert_eq!(owner_of(pipe).unwrap(), user);
    let handle =
        windows::Win32::Foundation::HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(pipe));
    let found = super::super::access_list::security_of(handle, DACL_SECURITY_INFORMATION).unwrap();
    let bytes: Vec<u8> = found.iter().flat_map(|part| part.to_le_bytes()).collect();
    let start = usize::try_from(u32::from_le_bytes(bytes[16..20].try_into().unwrap())).unwrap();
    // One entry (MS-DTYP, section 2.4.5), and it says who may.
    assert_eq!(bytes[start + 4..start + 6], [1, 0]);
    assert_eq!(bytes[start + 8], 0, "it allows something");
    let last = user.rsplit('-').next().unwrap();
    let entry = &bytes[start + 8..];
    let size = usize::from(u16::from_le_bytes(entry[2..4].try_into().unwrap()));
    let whom = u32::from_le_bytes(entry[size - 4..size].try_into().unwrap());
    assert_eq!(whom.to_string(), last, "the user and nobody else");
}

#[test]
fn a_pipe_of_somebody_else_is_recognised() {
    let place = Place::new();
    let stranger = place.environment.clone().of_somebody_else();
    let (_endpoint, mut visitors) = place.environment.listen(&place.lock).unwrap();
    let error = stranger.connect(&place.lock).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    let there = visitors.next().unwrap();
    // It was here and has gone without a word.
    if let Ok(there) = there {
        let mut all = Vec::new();
        let _ = there.until(Instant::now() + LONG).read_to_end(&mut all);
        assert!(all.is_empty());
    }
}

/// Somebody has the name already. The program does not become a part of that pipe, and is
/// reached as soon as the name is free.
#[test]
fn a_name_that_is_taken_is_waited_for() {
    let place = Place::new();
    let rights = only_for(&own_user().unwrap());
    let other = Pipe::create(&place.name(), &rights, true).unwrap();
    let (_endpoint, mut visitors) = place.environment.listen(&place.lock).unwrap();
    assert!(visitors.waiting.is_none());
    assert!(visitors.next().unwrap().is_err());
    drop(other);
    visitors.waiting = Some(Pipe::create(&place.name(), &rights, true).unwrap());
    place.is_reached(&mut visitors);
}

#[test]
fn nothing_is_left_of_a_program_that_has_ended() {
    let place = Place::new();
    for _ in 0..3 {
        let (endpoint, mut visitors) = place.environment.listen(&place.lock).unwrap();
        for _ in 0..3 {
            place.is_reached(&mut visitors);
        }
        drop(endpoint);
        assert!(visitors.next().is_none());
        drop(visitors);
        let error = place.environment.connect(&place.lock).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }
}

/// Everything together has to happen up to the moment that was given, and afterwards the
/// connection is as it was.
#[test]
fn nobody_can_stretch_a_period() {
    let place = Place::new();
    let (_endpoint, mut visitors) = place.environment.listen(&place.lock).unwrap();
    let here = place.environment.connect(&place.lock).unwrap();
    let there = visitors.next().unwrap().unwrap();
    let mut text = [0; 4];
    let error = there.until(Instant::now()).read(&mut text).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    // More than the system keeps, and nobody reads it.
    let soon = Instant::now() + Duration::from_millis(100);
    let error = here.until(soon).write_all(&[7; 1 << 20]).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
}

/// What was said before the end arrives.
#[test]
fn the_last_word_is_heard() {
    let place = Place::new();
    let (_endpoint, mut visitors) = place.environment.listen(&place.lock).unwrap();
    let here = place.environment.connect(&place.lock).unwrap();
    let there = visitors.next().unwrap().unwrap();
    there
        .until(Instant::now() + LONG)
        .write_all(b"end")
        .unwrap();
    drop(there);
    let mut all = Vec::new();
    here.until(Instant::now() + LONG)
        .read_to_end(&mut all)
        .unwrap();
    assert_eq!(all, b"end");
}

/// The lock keeps others from reading the file, but not from finding its number.
#[test]
fn a_locked_file_has_a_number() {
    let place = Place::new();
    assert!(
        fs::read(&place.lock).is_ok_and(|content| content.is_empty()) || {
            let mut file = File::open(&place.lock).unwrap();
            file.read(&mut [0]).is_err()
        }
    );
    assert!(!place.name().is_empty());
}
