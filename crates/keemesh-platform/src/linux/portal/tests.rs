//! Plays the desktop on a bus of its own, so that no dialog appears and the
//! test decides what the user does.

use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
};

use zbus::{
    blocking::connection::Builder,
    zvariant::{ObjectPath, OwnedValue},
};

use super::*;
use crate::testing::{TestFolder, skip};

/// A bus without any services.
struct Bus {
    daemon: Child,
    address: String,
    _folder: TestFolder,
}

impl Bus {
    /// The bus, or `None` with a note if there is no program for it.
    fn start() -> Option<Self> {
        let folder = TestFolder::new();
        let configuration = folder.path().join("bus.conf");
        let text = format!(
            "<busconfig><type>session</type><listen>unix:dir={}</listen>\
             <policy context=\"default\"><allow send_destination=\"*\" eavesdrop=\"true\"/>\
             <allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>",
            folder.path().display()
        );
        std::fs::write(&configuration, text).unwrap();
        let daemon = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", configuration.display()))
            .args(["--nofork", "--print-address"])
            .stdout(Stdio::piped())
            .spawn();
        let Ok(mut daemon) = daemon else {
            skip("dbus-daemon", "not installed");
            return None;
        };
        let mut address = String::new();
        let output = daemon.stdout.take().unwrap();
        BufReader::new(output).read_line(&mut address).unwrap();
        Some(Self {
            daemon,
            address: address.trim().to_owned(),
            _folder: folder,
        })
    }

    fn connect(&self) -> Connection {
        Builder::address(self.address.as_str())
            .unwrap()
            .build()
            .unwrap()
    }

    fn portal(&self) -> Portal {
        Portal {
            bus: Some(self.address.clone()),
        }
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

/// What the user of the played desktop does.
#[derive(Clone, Copy)]
enum User {
    Chooses(&'static [&'static str]),
    Cancels,
    /// The dialog ends by itself.
    Loses,
    /// The whole service ends.
    Crashes,
}

/// What arrived at the desktop: the method, its second argument and the
/// options, all as text.
type Log = Arc<Mutex<Vec<(String, String)>>>;

/// The service. Its answer waits in another thread for the end of the call.
struct Desktop {
    user: User,
    log: Log,
    connection: Arc<Mutex<Option<Connection>>>,
}

const HANDLE: &str = "/org/freedesktop/portal/desktop/request/1_1/example";

impl Desktop {
    fn start(bus: &Bus, user: User) -> Log {
        let log = Log::default();
        let connection = Arc::default();
        let desktop = || Desktop {
            user,
            log: Arc::clone(&log),
            connection: Arc::clone(&connection),
        };
        let service = Builder::address(bus.address.as_str())
            .and_then(|builder| builder.serve_at(OBJECT, FileChooser(desktop())))
            .and_then(|builder| builder.serve_at(OBJECT, OpenUri(desktop())))
            .and_then(|builder| builder.name(SERVICE)?.build())
            .unwrap();
        *connection.lock().unwrap() = Some(service);
        log
    }

    fn call(&self, method: &str, subject: &str, options: &HashMap<String, OwnedValue>) -> Handle {
        let mut options: Vec<_> = options.iter().map(|(k, v)| format!("{k}={v:?}")).collect();
        options.sort();
        let what = (format!("{method} {subject}"), options.join(" "));
        self.log.lock().unwrap().push(what);
        let user = self.user;
        let connection = Arc::clone(&self.connection);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            let mut connection = connection.lock().unwrap();
            let service = connection.as_ref().unwrap();
            match user {
                User::Chooses(addresses) => respond(service, 0, addresses),
                User::Cancels => respond(service, 1, &[]),
                User::Loses => respond(service, 2, &[]),
                User::Crashes => connection.take().unwrap().close().unwrap(),
            }
        });
        ObjectPath::from_static_str_unchecked(HANDLE).into()
    }
}

type Handle = OwnedObjectPath;

fn respond(from: &Connection, code: u32, addresses: &[&str]) {
    let results = HashMap::from([("uris", Value::from(addresses.to_vec()))]);
    from.emit_signal(None::<&str>, HANDLE, REQUEST, "Response", &(code, results))
        .unwrap();
}

struct FileChooser(Desktop);

#[zbus::interface(name = "org.freedesktop.portal.FileChooser")]
#[allow(clippy::needless_pass_by_value)]
impl FileChooser {
    fn open_file(&self, _p: &str, title: &str, options: HashMap<String, OwnedValue>) -> Handle {
        self.0.call("OpenFile", title, &options)
    }

    fn save_file(&self, _p: &str, title: &str, options: HashMap<String, OwnedValue>) -> Handle {
        self.0.call("SaveFile", title, &options)
    }
}

struct OpenUri(Desktop);

#[zbus::interface(name = "org.freedesktop.portal.OpenURI")]
#[allow(clippy::needless_pass_by_value)]
impl OpenUri {
    #[zbus(name = "OpenURI")]
    fn open_uri(&self, _p: &str, uri: &str, options: HashMap<String, OwnedValue>) -> Handle {
        self.0.call("OpenURI", uri, &options)
    }
}

fn request() -> DialogRequest {
    DialogRequest {
        title: "Choose".into(),
        filters: vec![FileFilter {
            name: "Databases".into(),
            patterns: vec!["*.kdbx".into(), "*.KDBX".into()],
        }],
        folder: Some("/some/folder".into()),
        file_name: Some("new.kdbx".into()),
    }
}

#[test]
fn a_chosen_file_is_returned() {
    let Some(bus) = Bus::start() else { return };
    let log = Desktop::start(&bus, User::Chooses(&["file:///a%20b/c.kdbx"]));
    let portal = bus.portal();
    let expected = Some(PathBuf::from("/a b/c.kdbx"));
    assert_eq!(portal.open_file(&request()).unwrap(), expected);
    assert_eq!(portal.save_file(&request()).unwrap(), expected);
    let log = log.lock().unwrap();
    assert_eq!(log[0].0, "OpenFile Choose");
    assert_eq!(log[1].0, "SaveFile Choose");
    for expected in ["*.kdbx", "*.KDBX", "Databases", "current_folder"] {
        assert!(log[0].1.contains(expected), "{log:?}");
        assert!(log[1].1.contains(expected), "{log:?}");
    }
    assert!(!log[0].1.contains("new.kdbx"));
    assert!(log[1].1.contains("new.kdbx"));
}

#[test]
fn a_cancelled_dialog_is_no_error() {
    let Some(bus) = Bus::start() else { return };
    Desktop::start(&bus, User::Cancels);
    assert_eq!(bus.portal().open_file(&request()).unwrap(), None);
}

/// Without these the thread would wait for ever, or the program would take
/// the end of the dialog for a decision.
#[test]
fn a_dialog_that_ends_without_an_answer_is_an_error() {
    for user in [User::Loses, User::Crashes] {
        let Some(bus) = Bus::start() else { return };
        Desktop::start(&bus, user);
        let error = bus.portal().open_file(&request()).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::ConnectionAborted);
    }
}

#[test]
fn a_file_without_a_path_is_an_error() {
    for addresses in [&["sftp://server/a"][..], &[]] {
        let Some(bus) = Bus::start() else { return };
        Desktop::start(&bus, User::Chooses(addresses));
        let error = bus.portal().open_file(&request()).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Unsupported);
    }
}

#[test]
fn a_desktop_without_dialogs_is_an_error() {
    let Some(bus) = Bus::start() else { return };
    let error = bus.portal().open_file(&request()).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Unsupported);
    let nowhere = Portal {
        bus: Some("unix:path=/missing/bus".into()),
    };
    assert!(nowhere.open_file(&request()).is_err());
}

/// Every program on the bus can send a signal with this name.
#[test]
fn only_the_service_can_answer() {
    let Some(bus) = Bus::start() else { return };
    Desktop::start(&bus, User::Chooses(&["file:///right"]));
    let other = bus.connect();
    let portal = bus.portal();
    std::thread::scope(|scope| {
        let chosen = scope.spawn(|| portal.open_file(&request()).unwrap());
        while !chosen.is_finished() {
            respond(&other, 0, &["file:///wrong"]);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(chosen.join().unwrap(), Some(PathBuf::from("/right")));
    });
}

#[test]
fn an_address_is_handed_to_the_desktop() {
    let Some(bus) = Bus::start() else { return };
    let log = Desktop::start(&bus, User::Chooses(&[]));
    let address = "https://example.org/a?b=c";
    bus.portal().open_address(address).unwrap();
    assert_eq!(log.lock().unwrap()[0].0, format!("OpenURI {address}"));
}

#[test]
fn the_path_of_an_address_is_found() {
    let path = |address| path_of(address).map(|path| path.into_os_string().into_vec());
    assert_eq!(path("file:///a/b.kdbx").unwrap(), b"/a/b.kdbx");
    assert_eq!(path("file://localhost/a").unwrap(), b"/a");
    assert_eq!(
        path("file:///a%20b/%C3%A4%25").unwrap(),
        "/a b/ä%".as_bytes()
    );
    // A name that is not UTF-8.
    assert_eq!(path("file:///%FF").unwrap(), b"/\xFF");
    for wrong in [
        "",
        "/a",
        "file:a",
        "file://server/a",
        "https://example.org/a",
        "file:///a%2",
        "file:///a%zz",
        "file:///a%00b",
    ] {
        assert_eq!(path(wrong), None, "{wrong}");
    }
}
