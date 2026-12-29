//! The keyring of the desktop, by the "Secret Service" of freedesktop.org.
//!
//! It is a service on the session bus (D-Bus) that several programs provide.
//! What it keeps is in collections, and each of them can be locked. To open one,
//! the service shows a dialog of its own: it returns a *prompt*, which begins
//! when it is told to and ends with the signal `Completed`.
//!
//! An entry of this program has the same label every time and a random
//! identifier. Whoever looks into the keyring sees neither the server nor the
//! user it belongs to.
//!
//! # On the way
//!
//! The session is of the kind "plain": the secret passes the bus as it is. The bus
//! is a socket of this computer that only programs of the same user can open, and
//! those could ask the keyring themselves.

use std::collections::HashMap;

use keemesh_core::{
    model::Uuid,
    secret::{SecretBytes, SecretText},
};
use zbus::{
    MatchRule, Message,
    blocking::{Connection, MessageIterator, fdo::DBusProxy},
    message::Type,
    zvariant::{DynamicDeserialize, ObjectPath, OwnedObjectPath, OwnedValue, Value},
};

use super::bus::Bus;
use crate::{Asking, SecretStore, SecretStoreError};

const SERVICE: &str = "org.freedesktop.secrets";
const OBJECT: &str = "/org/freedesktop/secrets";
const OF_SERVICE: &str = "org.freedesktop.Secret.Service";
const OF_COLLECTION: &str = "org.freedesktop.Secret.Collection";
const OF_ITEM: &str = "org.freedesktop.Secret.Item";
const OF_PROMPT: &str = "org.freedesktop.Secret.Prompt";
const IS_LOCKED: &str = "org.freedesktop.Secret.Error.IsLocked";

/// What every entry of this program is called.
const LABEL: &str = "KeeMesh";

/// The path that stands for "none".
const NONE: &str = "/";

type Result<T> = core::result::Result<T, SecretStoreError>;

/// A secret on the bus: the session, a parameter that "plain" does not need, the
/// secret itself and the kind of content.
type Wrapped = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

/// Calls a method of the service and reads the answer.
macro_rules! call {
    ($dialogue:expr, $object:expr, $interface:expr, $method:expr, $arguments:expr $(,)?) => {{
        let connection = &$dialogue.connection;
        let interface = Some($interface);
        read(&connection.call_method(Some(SERVICE), $object, interface, $method, $arguments))
    }};
}

/// The keyring.
#[derive(Debug, Default)]
pub(crate) struct Keyring {
    bus: Bus,
}

impl SecretStore for Keyring {
    fn store(&self, id: Uuid, secret: &SecretText) -> Result<()> {
        let dialogue = Dialogue::begin(&self.bus)?;
        let collection: OwnedObjectPath =
            call!(dialogue, OBJECT, OF_SERVICE, "ReadAlias", &("default",))?;
        // One that is new would need a password of its own. That is up to the user
        // and their desktop.
        if collection.as_str() == NONE {
            return Err(SecretStoreError::Unavailable);
        }
        dialogue.unlock(&collection)?;
        let before = dialogue.find(id)?;
        let attributes = attributes(id);
        let properties = HashMap::from([
            ("org.freedesktop.Secret.Item.Label", Value::from(LABEL)),
            (
                "org.freedesktop.Secret.Item.Attributes",
                Value::from(attributes),
            ),
        ]);
        let secret: Wrapped = (
            dialogue.session()?,
            Vec::new(),
            secret.expose().as_bytes().to_vec(),
            "text/plain; charset=utf8".to_owned(),
        );
        let (item, prompt): (OwnedObjectPath, OwnedObjectPath) = call!(
            dialogue,
            collection.as_str(),
            OF_COLLECTION,
            "CreateItem",
            &(properties, secret, true),
        )?;
        dialogue.follow(&prompt)?;
        // Another collection can have an older one. It would be found as well, and
        // a wrong password must never go to a server (NET-24).
        if item.as_str() != NONE {
            for old in before.into_iter().filter(|(old, _)| *old != item) {
                dialogue.delete(&old.0)?;
            }
        }
        Ok(())
    }

    fn fetch(&self, id: Uuid, asking: Asking) -> Result<Option<SecretText>> {
        let dialogue = Dialogue::begin(&self.bus)?;
        let mut found = dialogue.find(id)?;
        // One that is open comes first.
        found.sort_by_key(|(_, is_locked)| *is_locked);
        let Some((item, is_locked)) = found.into_iter().next() else {
            return Ok(None);
        };
        if is_locked {
            if asking == Asking::Never {
                return Err(SecretStoreError::Refused);
            }
            dialogue.unlock(&item)?;
        }
        let session = dialogue.session()?;
        let ((_, _, secret, _),): (Wrapped,) =
            call!(dialogue, item.as_str(), OF_ITEM, "GetSecret", &(session,))?;
        Ok(SecretText::from_utf8(SecretBytes::from(secret)))
    }

    fn delete(&self, id: Uuid) -> Result<()> {
        let dialogue = Dialogue::begin(&self.bus)?;
        for (item, is_locked) in dialogue.find(id)? {
            if is_locked {
                dialogue.unlock(&item)?;
            }
            dialogue.delete(&item)?;
        }
        Ok(())
    }
}

/// What an entry of this program is found by.
fn attributes(id: Uuid) -> HashMap<&'static str, String> {
    let id = id.as_bytes().iter().map(|byte| format!("{byte:02x}"));
    HashMap::from([
        ("application", LABEL.to_owned()),
        ("target", id.collect::<String>()),
    ])
}

/// A connection to the service, for one call from outside. It ends with it, and
/// the session as well.
struct Dialogue {
    connection: Connection,
}

impl Dialogue {
    fn begin(bus: &Bus) -> Result<Self> {
        let connection = bus.connect().map_err(|error| failure(&error))?;
        listen(&connection).map_err(|error| failure(&error))?;
        Ok(Self { connection })
    }

    /// Opens the session that a secret needs on its way.
    fn session(&self) -> Result<OwnedObjectPath> {
        let arguments = ("plain", Value::from(""));
        let (_, session): (OwnedValue, OwnedObjectPath) =
            call!(self, OBJECT, OF_SERVICE, "OpenSession", &arguments)?;
        Ok(session)
    }

    /// The entries with this identifier, and whether each of them is locked.
    fn find(&self, id: Uuid) -> Result<Vec<(OwnedObjectPath, bool)>> {
        let (open, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) =
            call!(self, OBJECT, OF_SERVICE, "SearchItems", &(attributes(id),))?;
        let open = open.into_iter().map(|item| (item, false));
        Ok(open
            .chain(locked.into_iter().map(|item| (item, true)))
            .collect())
    }

    /// Opens a collection or the one of an entry. The service asks the user if it
    /// is locked.
    fn unlock(&self, object: &OwnedObjectPath) -> Result<()> {
        let objects: Vec<ObjectPath<'_>> = vec![object.as_ref()];
        let (_, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) =
            call!(self, OBJECT, OF_SERVICE, "Unlock", &(objects,))?;
        self.follow(&prompt)
    }

    fn delete(&self, item: &OwnedObjectPath) -> Result<()> {
        let prompt: OwnedObjectPath = call!(self, item.as_str(), OF_ITEM, "Delete", &())?;
        self.follow(&prompt)
    }

    /// Lets the service ask the user, if it wants to, and waits for the answer.
    /// The user can take as long as they want.
    fn follow(&self, prompt: &OwnedObjectPath) -> Result<()> {
        if prompt.as_str() == NONE {
            return Ok(());
        }
        // Before the call, so that an answer without delay is not missed.
        let messages = MessageIterator::from(&self.connection);
        // No parent: the dialog is a window of its own.
        let reply = self.connection.call_method(
            Some(SERVICE),
            prompt.as_str(),
            Some(OF_PROMPT),
            "Prompt",
            &("",),
        );
        let reply = reply.map_err(|error| failure(&error))?;
        for message in messages {
            let message = message.map_err(|error| failure(&error))?;
            if let Some(answer) = answer(&message, &reply, prompt) {
                return answer;
            }
        }
        Err(SecretStoreError::Unavailable)
    }
}

fn read<R>(reply: &zbus::Result<Message>) -> Result<R>
where
    R: for<'d> DynamicDeserialize<'d>,
{
    let reply = reply.as_ref().map_err(failure)?;
    reply.body().deserialize().map_err(|error| failure(&error))
}

/// Tells the bus which signals are wanted: the ends of prompts, and the news that
/// the service has ended, after which none comes any more.
fn listen(connection: &Connection) -> zbus::Result<()> {
    let bus = DBusProxy::new(connection)?;
    let answers = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(SERVICE)?
        .interface(OF_PROMPT)?
        .member("Completed")?
        .build();
    bus.add_match_rule(answers)?;
    let owners = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender("org.freedesktop.DBus")?
        .interface("org.freedesktop.DBus")?
        .member("NameOwnerChanged")?
        .arg(0, SERVICE)?
        .build();
    bus.add_match_rule(owners)?;
    Ok(())
}

/// The end of a prompt, if `message` is one or says that none will come. `reply`
/// comes from the service, so its sender tells the service from every other
/// program on the bus.
fn answer(message: &Message, reply: &Message, prompt: &OwnedObjectPath) -> Option<Result<()>> {
    let header = message.header();
    if header.message_type() != Type::Signal {
        return None;
    }
    let service = reply.header();
    let service = service.sender()?;
    let member = header.member()?.as_str();
    if member == "NameOwnerChanged" {
        let (_, _, new): (String, String, String) = message.body().deserialize().ok()?;
        return (new != service.as_str()).then_some(Err(SecretStoreError::Unavailable));
    }
    let is_ours = member == "Completed"
        && header.sender() == Some(service)
        && header.path().map(|path| path.as_str()) == Some(prompt.as_str());
    if !is_ours {
        return None;
    }
    let end: zbus::Result<(bool, OwnedValue)> = message.body().deserialize();
    Some(match end {
        Ok((false, _)) => Ok(()),
        Ok((true, _)) => Err(SecretStoreError::Refused),
        Err(error) => Err(failure(&error)),
    })
}

/// Keeps the kind of an error and drops its text.
fn failure(error: &zbus::Error) -> SecretStoreError {
    match error {
        zbus::Error::MethodError(name, ..) if name.as_str() == IS_LOCKED => {
            SecretStoreError::Refused
        }
        _ => SecretStoreError::Unavailable,
    }
}

#[cfg(test)]
mod tests;
