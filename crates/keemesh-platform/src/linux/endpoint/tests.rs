use std::{ffi::OsStr, os::unix::fs::symlink, process::Command, sync::mpsc::channel, thread};

use super::*;
use crate::{files::LockFile, testing::TestFolder};

/// Longer than a computer with much other work needs for anything here.
const LONG: Duration = Duration::from_secs(300);

impl Environment {
    /// With a folder for sockets in this folder.
    pub(crate) fn in_folder(folder: &Path) -> Self {
        let runtime = folder.join("run");
        let _ = fs::create_dir(&runtime);
        Self {
            user: geteuid(),
            runtime: Some(runtime),
        }
    }

    /// For whom the programs of this user are foreign.
    pub(crate) fn of_somebody_else(self) -> Self {
        Self {
            user: Uid::from_raw(self.user.as_raw() + 1),
            ..self
        }
    }
}

/// A configuration that is locked.
struct Place {
    folder: TestFolder,
    environment: Environment,
    lock: PathBuf,
    _lock: LockFile,
}

impl Place {
    fn new() -> Self {
        let folder = TestFolder::new();
        let lock = folder.path().join("config").join("lock");
        Self {
            environment: Environment::in_folder(folder.path()),
            _lock: LockFile::lock(&lock).unwrap(),
            lock,
            folder,
        }
    }

    fn sockets(&self) -> PathBuf {
        self.folder.path().join("run").join("keemesh")
    }

    /// Opens a socket, and sends something through it.
    #[track_caller]
    fn is_reached(&self) -> (Endpoint, Visitors) {
        let (endpoint, mut visitors) = self.environment.listen(&self.lock).unwrap();
        let here = self.environment.connect(&self.lock).unwrap();
        let there = visitors.next().unwrap().unwrap();
        here.until(Instant::now() + LONG)
            .write_all(b"text")
            .unwrap();
        let mut text = [0; 4];
        let mut source = there.until(Instant::now() + LONG);
        source.read_exact(&mut text).unwrap();
        assert_eq!(&text, b"text");
        (endpoint, visitors)
    }
}

#[test]
fn only_the_user_can_reach_the_program_and_nothing_is_left() {
    let place = Place::new();
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let (endpoint, mut visitors) = place.is_reached();
    let socket = endpoint.path.clone();
    assert_eq!(socket.parent(), Some(place.sockets().as_path()));
    assert_eq!(mode(&socket), 0o600);
    assert_eq!(mode(&place.sockets()), 0o700);
    drop(endpoint);
    assert!(visitors.next().is_none());
    assert!(fs::symlink_metadata(&socket).is_err());
    assert_eq!(fs::read(&place.lock).unwrap(), b"", "nobody looks for it");
    assert!(place.environment.connect(&place.lock).is_err());
}

#[test]
fn other_users_are_not_heard() {
    let place = Place::new();
    let stranger = place.environment.clone().of_somebody_else();
    let (_endpoint, mut visitors) = stranger.listen(&place.lock).unwrap();
    let _here = place.environment.connect(&place.lock).unwrap();
    let error = visitors.next().unwrap().unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
}

/// So many wait already that the system takes no further connection.
#[test]
fn a_full_queue_keeps_nobody_waiting() {
    let place = Place::new();
    let path = place.folder.path().join("queue");
    let flags = SocketFlags::CLOEXEC;
    let queue = socket_with(AddressFamily::UNIX, SocketType::STREAM, flags, None).unwrap();
    rustix::net::bind(&queue, &SocketAddrUnix::new(&path).unwrap()).unwrap();
    rustix::net::listen(&queue, 0).unwrap();
    let waiting: Vec<_> = (0..).map_while(|_| connect_to(&path).ok()).collect();
    assert!(!waiting.is_empty());
}

/// Somebody else could have made the folder, or can write into it.
#[test]
fn a_folder_of_others_is_not_used() {
    let place = Place::new();
    let shared = place.sockets();
    let in_config = |what: &str| {
        let (endpoint, _visitors) = place.is_reached();
        assert_eq!(endpoint.path.parent(), place.lock.parent(), "{what}");
    };
    fs::create_dir(&shared).unwrap();
    fs::set_permissions(&shared, Permissions::from_mode(0o777)).unwrap();
    in_config("everybody can write");
    fs::remove_dir(&shared).unwrap();
    let elsewhere = place.folder.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    symlink(&elsewhere, &shared).unwrap();
    in_config("a link");
    fs::remove_file(&shared).unwrap();
    fs::write(&shared, "text").unwrap();
    in_config("a file");
}

/// The name of a socket has a limit of about 100 bytes, that of a folder not.
#[test]
fn a_long_path_is_no_obstacle() {
    let mut place = Place::new();
    let deep = place.folder.path().join("d".repeat(120));
    place.lock = deep.join("e".repeat(120)).join("lock");
    place.environment.runtime = None;
    let _lock = LockFile::lock(&place.lock).unwrap();
    let (endpoint, _visitors) = place.is_reached();
    assert_eq!(endpoint.path.parent(), place.lock.parent());
    let path = endpoint.path.clone();
    drop(endpoint);
    assert!(fs::symlink_metadata(path).is_err());
}

#[test]
fn what_a_crash_has_left_is_replaced_and_what_is_foreign_stays() {
    let place = Place::new();
    let (endpoint, _visitors) = place.is_reached();
    let path = endpoint.path.clone();
    drop(endpoint);
    drop(UnixListener::bind(&path).unwrap());
    let (endpoint, _visitors) = place.is_reached();
    assert_eq!(endpoint.path, path, "the same name, but a new socket");
    drop(endpoint);
    fs::write(&path, "text").unwrap();
    let (endpoint, _visitors) = place.is_reached();
    assert_ne!(endpoint.path, path);
    drop(endpoint);
    assert_eq!(fs::read(&path).unwrap(), b"text");
}

/// An address that is just being written counts as none.
#[test]
fn half_an_address_is_none() {
    let folder = TestFolder::new();
    let lock = folder.path().join("lock");
    let written = |content: &[u8]| {
        fs::write(&lock, content).unwrap();
        address_in(&lock).unwrap()
    };
    assert_eq!(written(b"/run/socket\0"), Some("/run/socket".into()));
    let odd = written(b"/run/s\xFF\0").unwrap();
    assert_eq!(odd, Path::new(OsStr::from_bytes(b"/run/s\xFF")));
    for wrong in [&b""[..], b"\0", b"/run/soc", b"run/socket\0", b"/a\0/b\0"] {
        assert_eq!(written(wrong), None, "{wrong:?}");
    }
    assert_eq!(written(&[b'/'; 5000]), None);
}

/// A pipe has no end as long as somebody has it open, and a start of the program would wait
/// for it for ever.
#[test]
fn a_pipe_in_the_place_of_the_lock_is_not_read() {
    let folder = TestFolder::new();
    let lock = folder.path().join("lock");
    let made = Command::new("mkfifo").arg(&lock).status().unwrap();
    assert!(made.success());
    let mut options = File::options();
    let mut pipe = options.read(true).write(true).open(&lock).unwrap();
    pipe.write_all(b"/run/socket\0").unwrap();
    let (sender, receiver) = channel();
    thread::spawn(move || sender.send(address_in(&lock).unwrap()));
    assert_eq!(receiver.recv_timeout(LONG), Ok(None));
}

/// Everything together has to happen up to the moment that was given.
#[test]
fn nobody_can_stretch_a_period() {
    let place = Place::new();
    let (_endpoint, mut visitors) = place.environment.listen(&place.lock).unwrap();
    let _here = place.environment.connect(&place.lock).unwrap();
    let there = visitors.next().unwrap().unwrap();
    let mut source = there.until(Instant::now());
    let error = source.read(&mut [0]).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
}
