//! Standby, shutdown and other users, as the login service of systemd
//! announces them. The interface is described in `org.freedesktop.login1(5)`.

use std::{collections::HashMap, env};

use zbus::{
    Message,
    blocking::{Connection, MessageIterator, fdo::DBusProxy},
    message::Type,
    zvariant::{OwnedFd, OwnedObjectPath, OwnedValue},
};

use super::{News, NobodyListens, is_available, is_from, object, subscribe};
use crate::{
    Delay,
    SystemEvent::{self, GoingToSleep, ScreenLocked, SessionEnding, UserSwitched},
    linux::bus::Bus,
};

/// What only this thread watches. It also hears of the end of the computer,
/// but not when the user signs out.
pub(super) const WATCHED: [SystemEvent; 2] = [GoingToSleep, UserSwitched];

const SERVICE: &str = "org.freedesktop.login1";
const OBJECT: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const SESSION: &str = "org.freedesktop.login1.Session";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// Stands for the session of the caller, or for the one with the screen if the
/// desktop has started the caller outside of it. It sends no signals.
const OWN_SESSION: &str = "/org/freedesktop/login1/session/auto";

/// Watches the bus until it ends.
pub(super) fn watch(bus: &Bus, news: &News) -> Result<(), NobodyListens> {
    let Ok(connection) = bus.connect() else {
        return news.unwatched(&WATCHED);
    };
    if !is_available(&connection, SERVICE) {
        return news.unwatched(&WATCHED);
    }
    let session = own_session(&connection).ok();
    if listen(&connection, session.as_ref()).is_err() {
        return news.unwatched(&WATCHED);
    }
    let messages = MessageIterator::from(&connection);
    if session.is_none() {
        news.unwatched(&[UserSwitched])?;
    }
    // Asking without a lock would be a race: the computer could sleep before
    // anything is locked. It is taken now and given away with the event.
    let mut lock = delay(&connection);
    for message in messages {
        let Ok(message) = message else { break };
        let heard = heard(&message).filter(|_| is_from(&connection, &message, SERVICE));
        match heard {
            Some(Heard::Begins(event)) => news.event(event, std::mem::take(&mut lock))?,
            Some(Heard::IsOver) => lock = delay(&connection),
            Some(Heard::Happens(event)) => news.event(event, Delay::default())?,
            None => {}
        }
    }
    news.unwatched(&WATCHED)
}

fn own_session(connection: &Connection) -> zbus::Result<OwnedObjectPath> {
    let own = object(connection, SERVICE, OWN_SESSION, SESSION)?;
    let id = own.get_property("Id");
    let id = id.or_else(|error| env::var("XDG_SESSION_ID").map_err(|_| error))?;
    let manager = object(connection, SERVICE, OBJECT, MANAGER)?;
    manager.call("GetSession", &(id,))
}

fn listen(connection: &Connection, session: Option<&OwnedObjectPath>) -> zbus::Result<()> {
    let bus = DBusProxy::new(connection)?;
    for member in ["PrepareForSleep", "PrepareForShutdown"] {
        subscribe(&bus, SERVICE, MANAGER, member, Some(OBJECT))?;
    }
    if let Some(session) = session {
        subscribe(&bus, SERVICE, SESSION, "Lock", Some(session))?;
        let changed = "PropertiesChanged";
        subscribe(&bus, SERVICE, PROPERTIES, changed, Some(session))?;
    }
    Ok(())
}

/// Asks the computer to wait before it sleeps or ends. If it does not want to,
/// the databases are locked as fast as possible.
fn delay(connection: &Connection) -> Delay {
    let ask = || -> zbus::Result<OwnedFd> {
        let manager = object(connection, SERVICE, OBJECT, MANAGER)?;
        // Who and why are for administrators, who can list such requests.
        let request = ("sleep:shutdown", "KeeMesh", "save and lock", "delay");
        manager.call("Inhibit", &request)
    };
    match ask() {
        // It waits until the file is closed.
        Ok(file) => Delay::new(move || drop(file)),
        Err(_) => Delay::default(),
    }
}

enum Heard {
    /// The computer waits before this happens.
    Begins(SystemEvent),
    /// It is awake again, or it does not shut down after all.
    IsOver,
    Happens(SystemEvent),
}

fn heard(message: &Message) -> Option<Heard> {
    let header = message.header();
    if header.message_type() != Type::Signal {
        return None;
    }
    let body = message.body();
    let prepare = |event| {
        let begins: bool = body.deserialize().ok()?;
        Some(if begins {
            Heard::Begins(event)
        } else {
            Heard::IsOver
        })
    };
    match (header.interface()?.as_str(), header.member()?.as_str()) {
        (MANAGER, "PrepareForSleep") => prepare(GoingToSleep),
        (MANAGER, "PrepareForShutdown") => prepare(SessionEnding),
        (SESSION, "Lock") => Some(Heard::Happens(ScreenLocked)),
        (PROPERTIES, "PropertiesChanged") => {
            let (_, changed, _): (String, HashMap<String, OwnedValue>, Vec<String>) =
                body.deserialize().ok()?;
            let is = |name: &str, wanted: bool| {
                let value = changed.get(name).map(bool::try_from);
                matches!(value, Some(Ok(value)) if value == wanted)
            };
            if is("Active", false) {
                Some(Heard::Happens(UserSwitched))
            } else if is("LockedHint", true) {
                Some(Heard::Happens(ScreenLocked))
            } else {
                None
            }
        }
        _ => None,
    }
}
