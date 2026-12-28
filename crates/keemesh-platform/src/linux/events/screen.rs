//! The screen and the session, as the desktop announces them.

use std::collections::HashMap;

use zbus::{
    Message,
    blocking::{Connection, MessageIterator, fdo::DBusProxy},
    message::Type,
    zvariant::{OwnedObjectPath, OwnedValue, Value},
};

use super::{News, NobodyListens, is_available, is_from, object, subscribe};
use crate::{
    Delay,
    SystemEvent::{self, ScreenLocked, SessionEnding},
    linux::{
        bus::Bus,
        portal::{OBJECT, REQUEST, SERVICE as PORTAL},
    },
};

/// What this thread watches.
pub(super) const WATCHED: [SystemEvent; 2] = [ScreenLocked, SessionEnding];

/// The services that lock the screen. The name of the service is also that of
/// its interface. They all send `ActiveChanged`, with `true` when the screen is
/// locked or the screen saver starts, from objects with different names.
const SCREEN_SAVERS: [&str; 5] = [
    "org.freedesktop.ScreenSaver",
    "org.gnome.ScreenSaver",
    "org.cinnamon.ScreenSaver",
    "org.mate.ScreenSaver",
    "org.xfce.ScreenSaver",
];

const INHIBIT: &str = "org.freedesktop.portal.Inhibit";

/// The first version of the interface that announces the end of the session.
const WITH_SESSION: u32 = 3;

/// The values of `session-state`.
const RUNNING: u32 = 1;
const QUERY_END: u32 = 2;

/// Watches the bus until it ends.
pub(super) fn watch(bus: &Bus, news: &News) -> Result<(), NobodyListens> {
    let Ok(connection) = bus.connect() else {
        return news.unwatched(&WATCHED);
    };
    if listen(&connection).is_err() {
        return news.unwatched(&WATCHED);
    }
    // Before the monitor is created, so that its answer is not missed.
    let messages = MessageIterator::from(&connection);
    if !SCREEN_SAVERS
        .iter()
        .any(|service| is_available(&connection, service))
    {
        news.unwatched(&[ScreenLocked])?;
    }
    let mut monitor = Monitor::create(&connection).ok();
    if monitor.is_none() {
        news.unwatched(&[SessionEnding])?;
    }
    for message in messages {
        let Ok(message) = message else { break };
        if let Some(service) = locked_by(&message) {
            if is_from(&connection, &message, &service) {
                news.event(ScreenLocked, Delay::default())?;
            }
        } else if let Some(monitor) = &mut monitor {
            monitor.hear(&connection, &message, news)?;
        }
    }
    // The bus ends with the session of the user.
    news.event(SessionEnding, Delay::default())?;
    news.unwatched(&WATCHED)
}

fn listen(connection: &Connection) -> zbus::Result<()> {
    let bus = DBusProxy::new(connection)?;
    for service in SCREEN_SAVERS {
        subscribe(&bus, service, service, "ActiveChanged", None)?;
    }
    subscribe(&bus, PORTAL, REQUEST, "Response", None)?;
    subscribe(&bus, PORTAL, INHIBIT, "StateChanged", Some(OBJECT))
}

/// The screen saver that says that it has started.
fn locked_by(message: &Message) -> Option<String> {
    let header = message.header();
    let service = header.interface()?.as_str();
    let is_active = header.message_type() == Type::Signal
        && SCREEN_SAVERS.contains(&service)
        && header.member()?.as_str() == "ActiveChanged"
        && message.body().deserialize().unwrap_or(false);
    is_active.then(|| service.to_owned())
}

/// The portal tells it about the session. It lives as long as the connection.
struct Monitor {
    /// The answer to it says whether the desktop supports this.
    request: OwnedObjectPath,
    is_locked: bool,
    session: u32,
}

impl Monitor {
    fn create(connection: &Connection) -> zbus::Result<Self> {
        let portal = object(connection, PORTAL, OBJECT, INHIBIT)?;
        let version: u32 = portal.get_property("version")?;
        if version < WITH_SESSION {
            return Err(zbus::Error::Unsupported);
        }
        // The portal wants to have a name for the session. It belongs to this
        // connection alone.
        let options = HashMap::from([("session_handle_token", Value::from("keemesh"))]);
        // No parent: there is no dialog.
        let reply = portal.call_method("CreateMonitor", &("", options))?;
        Ok(Self {
            request: reply.body().deserialize()?,
            is_locked: false,
            session: RUNNING,
        })
    }

    fn hear(
        &mut self,
        connection: &Connection,
        message: &Message,
        news: &News,
    ) -> Result<(), NobodyListens> {
        let header = message.header();
        if header.message_type() != Type::Signal || !is_from(connection, message, PORTAL) {
            return Ok(());
        }
        let body = message.body();
        match header.member().map(|name| name.as_str()) {
            Some("Response") if header.path() == Some(&*self.request) => {
                let answer = body.deserialize::<(u32, HashMap<String, OwnedValue>)>();
                if !matches!(answer, Ok((0, _))) {
                    news.unwatched(&[SessionEnding])?;
                }
            }
            Some("StateChanged") => {
                let state = body.deserialize::<(OwnedObjectPath, HashMap<String, OwnedValue>)>();
                if let Ok((monitor, state)) = state {
                    self.note(connection, &monitor, &state, news)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Every signal has the whole state, not only what has changed.
    fn note(
        &mut self,
        connection: &Connection,
        monitor: &OwnedObjectPath,
        state: &HashMap<String, OwnedValue>,
        news: &News,
    ) -> Result<(), NobodyListens> {
        if let Some(Ok(is_locked)) = state.get("screensaver-active").map(bool::try_from) {
            let was_locked = std::mem::replace(&mut self.is_locked, is_locked);
            if is_locked && !was_locked {
                news.event(ScreenLocked, Delay::default())?;
            }
        }
        if let Some(Ok(session)) = state.get("session-state").map(u32::try_from) {
            let before = std::mem::replace(&mut self.session, session);
            if session != before && session != RUNNING {
                let delay = if session == QUERY_END {
                    acknowledge(connection, monitor)
                } else {
                    Delay::default()
                };
                news.event(SessionEnding, delay)?;
            }
        }
        Ok(())
    }
}

/// The desktop asks every program before it ends the session, and waits a
/// moment for the answer.
fn acknowledge(connection: &Connection, monitor: &OwnedObjectPath) -> Delay {
    let (connection, monitor) = (connection.clone(), monitor.clone());
    Delay::new(move || {
        let answer = Message::method_call(OBJECT, "QueryEndResponse")
            .and_then(|message| message.destination(PORTAL))
            .and_then(|message| message.interface(INHIBIT))
            .and_then(|message| message.with_flags(zbus::message::Flags::NoReplyExpected))
            .and_then(|message| message.build(&(monitor,)));
        // Whoever ends the delay must not wait for the desktop. Without the
        // answer it goes on a little later.
        let _ = answer.and_then(|message| connection.send(&message));
    })
}
