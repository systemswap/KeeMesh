//! Plays the desktop and the login service on buses of its own. Nothing here
//! reaches the desktop of the user, and no screen is ever locked.

use std::{
    collections::HashMap,
    io::{PipeReader, Read, pipe},
    os::fd,
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, RecvTimeoutError, channel},
    },
    time::Duration,
};

use zbus::{
    blocking::connection,
    fdo,
    zvariant::{self, ObjectPath, OwnedObjectPath, Value},
};

use super::*;
use crate::{
    SystemEvent::{GoingToSleep, ScreenLocked, SessionEnding, UserSwitched},
    linux::{bus::testing::TestBus, portal},
};

/// How long something may take that has to come.
const PATIENCE: Duration = Duration::from_secs(10);
/// How long to wait for something that must not come.
const A_MOMENT: Duration = Duration::from_millis(200);

/// What arrives when both buses are watched.
struct Heard(Receiver<SystemNews>);

impl Heard {
    fn start(session: Bus, system: Bus) -> Self {
        let (sender, receiver) = channel();
        watch(session, system, &sender);
        Self(receiver)
    }

    fn next(&self) -> SystemNews {
        self.0.recv_timeout(PATIENCE).expect("news")
    }

    fn event(&self) -> (SystemEvent, Delay) {
        match self.next() {
            SystemNews::Event(event, delay) => (event, delay),
            SystemNews::Unwatched(event) => panic!("{event:?} cannot be watched"),
        }
    }

    fn assert_event(&self, expected: SystemEvent) {
        assert_eq!(self.event().0, expected);
    }

    fn assert_unwatched(&self, expected: &[SystemEvent]) {
        let mut missing = expected.to_vec();
        while !missing.is_empty() {
            match self.next() {
                SystemNews::Unwatched(event) if missing.contains(&event) => {
                    missing.retain(|other| *other != event);
                }
                other => panic!("{other:?} instead of {missing:?}"),
            }
        }
    }

    fn assert_silence(&self) {
        let news = self.0.recv_timeout(A_MOMENT);
        assert!(matches!(news, Err(RecvTimeoutError::Timeout)), "{news:?}");
    }

    /// Nothing can come any more.
    fn assert_end(&self) {
        let news = self.0.recv_timeout(PATIENCE);
        assert!(
            matches!(news, Err(RecvTimeoutError::Disconnected)),
            "{news:?}"
        );
    }
}

fn no_bus() -> Bus {
    Bus::At("unix:path=/missing/bus".to_owned())
}

/// A program with this name on the bus.
fn service(bus: &TestBus, name: &'static str) -> Connection {
    let connection = bus.bus().connect().unwrap();
    connection.request_name(name).unwrap();
    connection
}

fn active_changed(service: &Connection, name: &str, is_active: bool) {
    let object = "/some/object";
    service
        .emit_signal(None::<&str>, object, name, "ActiveChanged", &is_active)
        .unwrap();
}

/// Lets a program without a name send something to every single program on the
/// bus. Rules about senders do not hold it back.
fn as_a_stranger(bus: &TestBus, send: impl Fn(&Connection, Option<&str>) -> zbus::Result<()>) {
    let stranger = bus.bus().connect().unwrap();
    let names = DBusProxy::new(&stranger).unwrap().list_names().unwrap();
    for name in names.iter().filter(|name| name.starts_with(':')) {
        send(&stranger, Some(name)).unwrap();
    }
}

#[test]
fn a_locked_screen_is_heard_from_every_desktop() {
    for name in [
        "org.freedesktop.ScreenSaver",
        "org.gnome.ScreenSaver",
        "org.cinnamon.ScreenSaver",
        "org.mate.ScreenSaver",
        "org.xfce.ScreenSaver",
    ] {
        let Some(bus) = TestBus::start() else { return };
        let saver = service(&bus, name);
        let heard = Heard::start(bus.bus(), no_bus());
        // The portal is missing. This comes when everything else is ready.
        heard.assert_unwatched(&[GoingToSleep, UserSwitched, SessionEnding]);
        active_changed(&saver, name, false);
        active_changed(&saver, name, true);
        heard.assert_event(ScreenLocked);
        heard.assert_silence();
        as_a_stranger(&bus, |stranger, to| {
            stranger.emit_signal(to, "/some/object", name, "ActiveChanged", &true)
        });
        heard.assert_silence();
        // The next time counts as well.
        active_changed(&saver, name, false);
        active_changed(&saver, name, true);
        heard.assert_event(ScreenLocked);
    }
}

/// The program can start before the desktop is complete.
#[test]
fn a_screen_saver_can_start_later() {
    let Some(bus) = TestBus::start() else { return };
    let heard = Heard::start(bus.bus(), no_bus());
    heard.assert_unwatched(&[GoingToSleep, UserSwitched, ScreenLocked, SessionEnding]);
    let name = "org.gnome.ScreenSaver";
    active_changed(&service(&bus, name), name, true);
    heard.assert_event(ScreenLocked);
}

// The portal.

const MONITOR: &str = "/org/freedesktop/portal/desktop/session/1_1/example";
const REQUEST: &str = "/org/freedesktop/portal/desktop/request/1_1/example";
const INHIBIT: &str = "org.freedesktop.portal.Inhibit";

/// Tells the test what the program has called.
type Calls = Arc<Mutex<std::sync::mpsc::Sender<String>>>;

struct Inhibit {
    version: u32,
    calls: Calls,
}

#[zbus::interface(name = "org.freedesktop.portal.Inhibit")]
impl Inhibit {
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        self.version
    }

    fn create_monitor(
        &self,
        _parent: &str,
        options: HashMap<String, zvariant::OwnedValue>,
    ) -> fdo::Result<OwnedObjectPath> {
        // Without it the real one refuses the call.
        if !options.contains_key("session_handle_token") {
            return Err(fdo::Error::Failed("Missing token".into()));
        }
        self.calls.lock().unwrap().send("monitor".into()).unwrap();
        Ok(ObjectPath::from_static_str_unchecked(REQUEST).into())
    }

    fn query_end_response(&self, monitor: OwnedObjectPath) {
        self.calls
            .lock()
            .unwrap()
            .send(monitor.to_string())
            .unwrap();
    }
}

struct Portal {
    connection: Connection,
    calls: Receiver<String>,
}

impl Portal {
    fn start(bus: &TestBus, version: u32) -> Self {
        let (sender, calls) = channel();
        let inhibit = Inhibit {
            version,
            calls: Arc::new(Mutex::new(sender)),
        };
        let connection = connection::Builder::address(bus.address.as_str())
            .and_then(|builder| builder.serve_at(portal::OBJECT, inhibit))
            .and_then(|builder| builder.name(portal::SERVICE)?.build())
            .unwrap();
        Self { connection, calls }
    }

    fn respond(&self, code: u32) {
        let results = HashMap::from([("session_handle", Value::from(MONITOR))]);
        let body = (code, results);
        self.connection
            .emit_signal(None::<&str>, REQUEST, portal::REQUEST, "Response", &body)
            .unwrap();
    }

    fn state(&self, is_locked: bool, session: u32) {
        self.connection
            .emit_signal(
                None::<&str>,
                portal::OBJECT,
                INHIBIT,
                "StateChanged",
                &state(is_locked, session),
            )
            .unwrap();
    }
}

type State = (ObjectPath<'static>, HashMap<&'static str, Value<'static>>);

fn state(is_locked: bool, session: u32) -> State {
    let state = HashMap::from([
        ("screensaver-active", is_locked.into()),
        ("session-state", session.into()),
    ]);
    (ObjectPath::from_static_str_unchecked(MONITOR), state)
}

#[test]
fn the_end_of_the_session_waits_for_the_program() {
    let Some(bus) = TestBus::start() else { return };
    let portal = Portal::start(&bus, 3);
    let heard = Heard::start(bus.bus(), no_bus());
    heard.assert_unwatched(&[GoingToSleep, UserSwitched, ScreenLocked]);
    assert_eq!(portal.calls.recv_timeout(PATIENCE).unwrap(), "monitor");
    portal.respond(0);
    portal.state(false, 1);
    portal.state(true, 1);
    heard.assert_event(ScreenLocked);
    // The same state once more is nothing new.
    portal.state(true, 1);
    as_a_stranger(&bus, |stranger, to| {
        let state = state(false, 3);
        stranger.emit_signal(to, portal::OBJECT, INHIBIT, "StateChanged", &state)
    });
    heard.assert_silence();

    portal.state(true, 2);
    let (event, delay) = heard.event();
    assert_eq!(event, SessionEnding);
    assert!(portal.calls.recv_timeout(A_MOMENT).is_err());
    drop(delay);
    assert_eq!(portal.calls.recv_timeout(PATIENCE).unwrap(), MONITOR);
    portal.state(false, 2);
    heard.assert_silence();
    // The user has changed their mind, and later they do sign out.
    portal.state(false, 1);
    heard.assert_silence();
    portal.state(false, 2);
    heard.assert_event(SessionEnding);
    portal.state(false, 3);
    heard.assert_event(SessionEnding);
}

#[test]
fn a_portal_that_does_not_know_the_session_is_reported() {
    let Some(bus) = TestBus::start() else { return };
    let _portal = Portal::start(&bus, 2);
    let heard = Heard::start(bus.bus(), no_bus());
    heard.assert_unwatched(&[GoingToSleep, UserSwitched, ScreenLocked, SessionEnding]);

    let Some(bus) = TestBus::start() else { return };
    let portal = Portal::start(&bus, 3);
    let heard = Heard::start(bus.bus(), no_bus());
    heard.assert_unwatched(&[GoingToSleep, UserSwitched, ScreenLocked]);
    assert_eq!(portal.calls.recv_timeout(PATIENCE).unwrap(), "monitor");
    heard.assert_silence();
    // The desktop behind it does not support it.
    portal.respond(2);
    heard.assert_unwatched(&[SessionEnding]);
}

// The login service.

const LOGIN: &str = "org.freedesktop.login1";
const MANAGER: &str = "/org/freedesktop/login1";
const SESSION: &str = "/org/freedesktop/login1/session/_37";
const OTHER_SESSION: &str = "/org/freedesktop/login1/session/_38";

/// What the test gets for every lock: its request, and the end of a pipe that
/// is closed when the program releases it.
type Locks = Arc<Mutex<std::sync::mpsc::Sender<(String, PipeReader)>>>;

struct Manager {
    locks: Locks,
    is_refusing: bool,
}

#[zbus::interface(name = "org.freedesktop.login1.Manager")]
#[allow(clippy::needless_pass_by_value)]
impl Manager {
    fn get_session(&self, id: &str) -> fdo::Result<OwnedObjectPath> {
        if id == "7" {
            Ok(ObjectPath::from_static_str_unchecked(SESSION).into())
        } else {
            Err(fdo::Error::Failed("no such session".into()))
        }
    }

    fn inhibit(
        &self,
        what: &str,
        who: &str,
        _why: &str,
        mode: &str,
    ) -> fdo::Result<zvariant::OwnedFd> {
        let (reader, writer) = pipe().unwrap();
        let request = format!("{what} {who} {mode}");
        self.locks.lock().unwrap().send((request, reader)).unwrap();
        if self.is_refusing {
            return Err(fdo::Error::AccessDenied("not from here".into()));
        }
        Ok(fd::OwnedFd::from(writer).into())
    }
}

/// The object that stands for the session of the caller.
struct OwnSession;

#[zbus::interface(name = "org.freedesktop.login1.Session")]
impl OwnSession {
    #[zbus(property)]
    fn id(&self) -> &'static str {
        "7"
    }
}

struct Login {
    connection: Connection,
    locks: Receiver<(String, PipeReader)>,
}

impl Login {
    fn start(bus: &TestBus, has_session: bool, is_refusing: bool) -> Self {
        let (sender, locks) = channel();
        let manager = Manager {
            locks: Arc::new(Mutex::new(sender)),
            is_refusing,
        };
        let builder = connection::Builder::address(bus.address.as_str())
            .and_then(|builder| builder.serve_at(MANAGER, manager))
            .unwrap();
        let builder = if has_session {
            let own = format!("{MANAGER}/session/auto");
            builder.serve_at(own, OwnSession).unwrap()
        } else {
            builder
        };
        let connection = builder.name(LOGIN).unwrap().build().unwrap();
        Self { connection, locks }
    }

    /// The lock that the program has just taken. After it, every signal is
    /// heard.
    fn lock(&self) -> PipeReader {
        let (request, lock) = self.locks.recv_timeout(PATIENCE).unwrap();
        assert_eq!(request, "sleep:shutdown KeeMesh delay");
        lock
    }

    fn prepare(&self, member: &str, begins: bool) {
        let interface = "org.freedesktop.login1.Manager";
        self.connection
            .emit_signal(None::<&str>, MANAGER, interface, member, &begins)
            .unwrap();
    }

    fn changed(&self, session: &str, name: &str, value: bool) {
        let interface = "org.freedesktop.login1.Session";
        let changed = HashMap::from([(name, Value::from(value))]);
        let body = (interface, changed, Vec::<&str>::new());
        self.connection
            .emit_signal(
                None::<&str>,
                session,
                "org.freedesktop.DBus.Properties",
                "PropertiesChanged",
                &body,
            )
            .unwrap();
    }

    fn ask_to_lock(&self, session: &str) {
        let interface = "org.freedesktop.login1.Session";
        self.connection
            .emit_signal(None::<&str>, session, interface, "Lock", &())
            .unwrap();
    }
}

/// Tells when a lock is released.
fn released(mut lock: PipeReader) -> Receiver<()> {
    let (sender, receiver) = channel();
    thread::spawn(move || {
        assert_eq!(lock.read(&mut [0]).unwrap(), 0);
        let _ = sender.send(());
    });
    receiver
}

/// The login service alone, on a bus of the computer. The desktop is missing.
fn with_login(bus: &TestBus, has_session: bool, is_refusing: bool) -> (Login, Heard) {
    let login = Login::start(bus, has_session, is_refusing);
    let heard = Heard::start(no_bus(), bus.bus());
    heard.assert_unwatched(if has_session {
        &[ScreenLocked, SessionEnding]
    } else {
        &[ScreenLocked, SessionEnding, UserSwitched]
    });
    (login, heard)
}

#[test]
fn standby_and_shutdown_wait_until_everything_is_locked() {
    let Some(bus) = TestBus::start() else { return };
    let (login, heard) = with_login(&bus, true, false);
    let mut lock = login.lock();
    for (member, expected) in [
        ("PrepareForSleep", GoingToSleep),
        ("PrepareForSleep", GoingToSleep),
        ("PrepareForShutdown", SessionEnding),
        // A shutdown can be cancelled.
        ("PrepareForSleep", GoingToSleep),
    ] {
        let released = released(lock);
        login.prepare(member, true);
        let (event, delay) = heard.event();
        assert_eq!(event, expected);
        assert!(released.recv_timeout(A_MOMENT).is_err(), "{member}");
        drop(delay);
        released.recv_timeout(PATIENCE).unwrap();
        // There is no lock while the computer sleeps, and a new one after it.
        assert!(login.locks.try_recv().is_err());
        login.prepare(member, false);
        lock = login.lock();
    }
    heard.assert_silence();
}

/// Otherwise another user could use up the lock and make the next standby
/// come before anything is locked.
#[test]
fn only_the_login_service_announces_standby() {
    let Some(bus) = TestBus::start() else { return };
    let (login, heard) = with_login(&bus, true, false);
    let _lock = login.lock();
    let interface = "org.freedesktop.login1.Manager";
    as_a_stranger(&bus, |stranger, to| {
        stranger.emit_signal(to, MANAGER, interface, "PrepareForSleep", &true)
    });
    heard.assert_silence();
    login.prepare("PrepareForSleep", true);
    let (_, delay) = heard.event();
    assert_eq!(format!("{delay:?}"), "Delay(waits)");
}

#[test]
fn the_own_session_is_watched() {
    let Some(bus) = TestBus::start() else { return };
    let (login, heard) = with_login(&bus, true, false);
    let _lock = login.lock();
    for harmless in [
        ("Active", true),
        ("LockedHint", false),
        ("IdleHint", true),
        ("IdleHint", false),
    ] {
        login.changed(SESSION, harmless.0, harmless.1);
    }
    login.changed(OTHER_SESSION, "Active", false);
    login.ask_to_lock(OTHER_SESSION);
    heard.assert_silence();
    login.changed(SESSION, "Active", false);
    heard.assert_event(UserSwitched);
    login.changed(SESSION, "LockedHint", true);
    heard.assert_event(ScreenLocked);
    login.ask_to_lock(SESSION);
    heard.assert_event(ScreenLocked);
}

/// A program that was started over the network has no session at the screen,
/// and may not delay anything.
#[test]
fn standby_is_heard_without_a_session_and_without_a_delay() {
    let Some(bus) = TestBus::start() else { return };
    let (login, heard) = with_login(&bus, false, true);
    drop(login.lock());
    login.prepare("PrepareForSleep", true);
    let (event, delay) = heard.event();
    assert_eq!(event, GoingToSleep);
    assert_eq!(format!("{delay:?}"), "Delay(none)");
}

#[test]
fn without_any_service_everything_is_reported() {
    let heard = Heard::start(no_bus(), no_bus());
    heard.assert_unwatched(&SystemEvent::ALL);
    heard.assert_end();

    let Some(bus) = TestBus::start() else { return };
    let heard = Heard::start(bus.bus(), bus.bus());
    heard.assert_unwatched(&SystemEvent::ALL);
    heard.assert_silence();
}

/// The bus of the user ends when they sign out. Not every desktop says so
/// before.
#[test]
fn the_end_of_the_bus_is_the_end_of_the_session() {
    let Some(session) = TestBus::start() else {
        return;
    };
    let Some(system) = TestBus::start() else {
        return;
    };
    let login = Login::start(&system, true, false);
    let heard = Heard::start(session.bus(), system.bus());
    heard.assert_unwatched(&[ScreenLocked, SessionEnding]);
    let _lock = login.lock();
    drop(session);
    heard.assert_event(SessionEnding);
    heard.assert_unwatched(&[ScreenLocked, SessionEnding]);
    drop(login);
    drop(system);
    heard.assert_unwatched(&[GoingToSleep, UserSwitched]);
    heard.assert_end();
}

/// The computer never waits for a program that does not listen any more.
#[test]
fn nobody_who_listens_delays_nothing() {
    let Some(bus) = TestBus::start() else { return };
    let (login, heard) = with_login(&bus, true, false);
    let released = released(login.lock());
    drop(heard);
    login.prepare("PrepareForSleep", true);
    released.recv_timeout(PATIENCE).unwrap();
    // The watching has ended with it.
    login.prepare("PrepareForSleep", false);
    assert!(login.locks.recv_timeout(A_MOMENT).is_err());
}
