//! What desktops and the login service announce on the buses.
//!
//! One thread listens to the bus of the user, where the desktop is, and one to
//! that of the computer, where the login service of systemd is. Each says what
//! it cannot watch, and ends when there is nothing to wait for or nobody
//! listens.

mod login;
mod screen;

use std::{sync::mpsc::Sender, thread};

use zbus::{
    MatchRule, Message,
    blocking::{Connection, Proxy, fdo::DBusProxy, proxy::Builder},
    message::Type,
    names::{BusName, WellKnownName},
    proxy::CacheProperties,
};

use super::bus::Bus;
use crate::{Delay, SystemEvent, SystemNews};

/// Nobody wants to have the news any more.
struct NobodyListens;

/// Where the news go.
#[derive(Clone)]
struct News(Sender<SystemNews>);

impl News {
    fn event(&self, event: SystemEvent, delay: Delay) -> Result<(), NobodyListens> {
        self.tell(SystemNews::Event(event, delay))
    }

    fn unwatched(&self, events: &[SystemEvent]) -> Result<(), NobodyListens> {
        let mut events = events.iter();
        events.try_for_each(|event| self.tell(SystemNews::Unwatched(*event)))
    }

    fn tell(&self, news: SystemNews) -> Result<(), NobodyListens> {
        self.0.send(news).map_err(|_| NobodyListens)
    }
}

/// Starts to watch the system.
pub(crate) fn watch_system(news: &Sender<SystemNews>) {
    watch(Bus::Session, Bus::System, news);
}

fn watch(session: Bus, system: Bus, news: &Sender<SystemNews>) {
    let news = News(news.clone());
    start(&news, &screen::WATCHED, move |news| {
        screen::watch(&session, news)
    });
    start(&news, &login::WATCHED, move |news| {
        login::watch(&system, news)
    });
}

fn start(
    news: &News,
    watched: &[SystemEvent],
    watch: impl FnOnce(&News) -> Result<(), NobodyListens> + Send + 'static,
) {
    let own = news.clone();
    // Without a listener there is nothing left to do.
    let run = move || drop(watch(&own));
    if thread::Builder::new().spawn(run).is_err() {
        let _ = news.unwatched(watched);
    }
}

/// Asks the bus for a signal of a service.
fn subscribe(
    bus: &DBusProxy<'_>,
    service: &'static str,
    interface: &'static str,
    member: &'static str,
    object: Option<&str>,
) -> zbus::Result<()> {
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(service)?
        .interface(interface)?
        .member(member)?;
    let rule = match object {
        Some(object) => rule.path(object)?,
        None => rule,
    };
    Ok(bus.add_match_rule(rule.build())?)
}

/// Whether a signal really comes from this service. Every program can send one
/// with the same name, and one from another user could end the delay before
/// standby early. If the bus does not say who it is, the signal counts.
fn is_from(connection: &Connection, message: &Message, service: &str) -> bool {
    let ask = || -> zbus::Result<bool> {
        let bus = DBusProxy::new(connection)?;
        let owner = bus.get_name_owner(service.try_into()?)?;
        Ok(message.header().sender() == Some(&*owner))
    };
    ask().unwrap_or(true)
}

/// An object of a service. Its properties are asked for each time and not
/// watched.
fn object<'a>(
    connection: &Connection,
    service: &'a str,
    path: &'a str,
    interface: &'a str,
) -> zbus::Result<Proxy<'a>> {
    Builder::new(connection)
        .destination(service)?
        .path(path)?
        .interface(interface)?
        .cache_properties(CacheProperties::No)
        .build()
}

/// Whether a service is running or is started when somebody needs it.
fn is_available(connection: &Connection, service: &'static str) -> bool {
    let ask = || -> zbus::Result<bool> {
        let bus = DBusProxy::new(connection)?;
        let name = BusName::from(WellKnownName::try_from(service)?);
        Ok(bus.name_has_owner(name)?
            || bus
                .list_activatable_names()?
                .iter()
                .any(|name| name.as_str() == service))
    };
    ask().unwrap_or(false)
}

#[cfg(test)]
mod tests;
