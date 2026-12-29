//! Plays the keyring on a bus of its own. Nothing here reaches the keyring of the
//! user.

use std::sync::{Arc, Mutex, MutexGuard};

use zbus::{
    fdo, interface,
    message::Header,
    object_server::SignalEmitter,
    zvariant::{ObjectPath, OwnedObjectPath, OwnedValue},
};

use super::*;
use crate::linux::bus::testing::TestBus;

const DEFAULT: &str = "/org/freedesktop/secrets/collection/one";
const OTHER: &str = "/org/freedesktop/secrets/collection/other";
const SESSION: &str = "/org/freedesktop/secrets/session/s1";
const PROMPT: &str = "/org/freedesktop/secrets/prompt/p1";

#[derive(Debug, Clone)]
struct Entry {
    path: String,
    label: String,
    attributes: HashMap<String, String>,
    secret: Vec<u8>,
}

/// What the user does when they are asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Reaction {
    #[default]
    Opens,
    Dismisses,
    /// The service ends while it asks.
    Ends,
}

#[derive(Debug, Default)]
struct State {
    entries: Vec<Entry>,
    has_no_collection: bool,
    is_locked: bool,
    asks_before_deleting: bool,
    /// Another program has locked it since the entry was found.
    is_locked_since: bool,
    reaction: Reaction,
    /// How often the user was asked.
    prompts: usize,
    created: usize,
    /// The names that something was asked under, and the kinds of session.
    sessions: Vec<String>,
}

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<State>>);

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }
}

fn path(text: &str) -> OwnedObjectPath {
    ObjectPath::try_from(text).unwrap().into()
}

struct Service(Shared);

#[interface(name = "org.freedesktop.Secret.Service")]
impl Service {
    fn open_session(
        &self,
        algorithm: &str,
        _input: OwnedValue,
    ) -> fdo::Result<(OwnedValue, OwnedObjectPath)> {
        self.0.lock().sessions.push(algorithm.to_owned());
        let empty = OwnedValue::try_from(Value::from("")).unwrap();
        Ok((empty, path(SESSION)))
    }

    fn read_alias(&self, name: &str) -> OwnedObjectPath {
        assert_eq!(name, "default");
        let has_none = self.0.lock().has_no_collection;
        path(if has_none { "/" } else { DEFAULT })
    }

    fn search_items(
        &self,
        attributes: HashMap<String, String>,
    ) -> (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) {
        let state = self.0.lock();
        let has = |entry: &&Entry| {
            let mut wanted = attributes.iter();
            wanted.all(|(name, value)| entry.attributes.get(name) == Some(value))
        };
        let found = state.entries.iter().filter(has);
        let found = found.map(|entry| path(&entry.path)).collect();
        if state.is_locked {
            (Vec::new(), found)
        } else {
            (found, Vec::new())
        }
    }

    fn unlock(&self, objects: Vec<OwnedObjectPath>) -> (Vec<OwnedObjectPath>, OwnedObjectPath) {
        if self.0.lock().is_locked {
            (Vec::new(), path(PROMPT))
        } else {
            (objects, path("/"))
        }
    }
}

struct Collection(Shared);

#[interface(name = "org.freedesktop.Secret.Collection")]
impl Collection {
    async fn create_item(
        &self,
        properties: HashMap<String, OwnedValue>,
        secret: Wrapped,
        replace: bool,
        #[zbus(object_server)] server: &zbus::ObjectServer,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<(OwnedObjectPath, OwnedObjectPath)> {
        let object = {
            let mut state = self.0.lock();
            assert!(!state.is_locked, "nobody opened it before");
            assert_eq!(secret.0.as_str(), SESSION);
            let text = |name: &str| properties[name].try_clone().unwrap();
            let label = text("org.freedesktop.Secret.Item.Label");
            let attributes = text("org.freedesktop.Secret.Item.Attributes");
            let attributes: HashMap<String, String> = attributes.try_into().unwrap();
            if replace {
                let own = header.path().unwrap().as_str().to_owned();
                let is_old =
                    |it: &Entry| it.attributes == attributes && it.path.starts_with(own.as_str());
                state.entries.retain(|entry| !is_old(entry));
            }
            state.created += 1;
            let object = format!("{DEFAULT}/{}", state.created);
            state.entries.push(Entry {
                path: object.clone(),
                label: label.try_into().unwrap(),
                attributes,
                secret: secret.2,
            });
            object
        };
        server.at(object.as_str(), Item(self.0.clone())).await?;
        Ok((path(&object), path("/")))
    }
}

struct Item(Shared);

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.Secret.Error")]
enum Refusal {
    #[zbus(error)]
    ZBus(zbus::Error),
    IsLocked(String),
}

#[interface(name = "org.freedesktop.Secret.Item")]
impl Item {
    fn get_secret(
        &self,
        session: OwnedObjectPath,
        #[zbus(header)] header: Header<'_>,
    ) -> core::result::Result<(Wrapped,), Refusal> {
        let state = self.0.lock();
        if state.is_locked || state.is_locked_since {
            return Err(Refusal::IsLocked("with a text".to_owned()));
        }
        let own = header.path().unwrap().as_str();
        let entry = state.entries.iter().find(|entry| entry.path == own);
        let secret = entry.unwrap().secret.clone();
        // One structure, not its four parts.
        Ok(((session, Vec::new(), secret, "text/plain".to_owned()),))
    }

    fn delete(&self, #[zbus(header)] header: Header<'_>) -> OwnedObjectPath {
        let mut state = self.0.lock();
        if state.asks_before_deleting {
            return path(PROMPT);
        }
        let own = header.path().unwrap().as_str();
        state.entries.retain(|entry| entry.path != own);
        path("/")
    }
}

struct Prompt(Shared);

#[interface(name = "org.freedesktop.Secret.Prompt")]
impl Prompt {
    async fn prompt(
        &self,
        _window: &str,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
        #[zbus(connection)] connection: &zbus::Connection,
    ) -> fdo::Result<()> {
        let reaction = {
            let mut state = self.0.lock();
            state.prompts += 1;
            if state.reaction == Reaction::Opens {
                state.is_locked = false;
            }
            state.reaction
        };
        if reaction == Reaction::Ends {
            connection.release_name(SERVICE).await?;
            return Ok(());
        }
        let result = Value::from(Vec::<ObjectPath<'_>>::new());
        Self::completed(&emitter, reaction == Reaction::Dismisses, result).await?;
        Ok(())
    }

    #[zbus(signal)]
    async fn completed(
        emitter: &SignalEmitter<'_>,
        dismissed: bool,
        result: Value<'_>,
    ) -> zbus::Result<()>;
}

/// A bus with a keyring.
struct Desktop {
    bus: TestBus,
    state: Shared,
    service: Connection,
}

impl Desktop {
    fn start() -> Option<Self> {
        let bus = TestBus::start()?;
        let state = Shared::default();
        let service = bus.bus().connect().unwrap();
        let server = service.object_server();
        server.at(OBJECT, Service(state.clone())).unwrap();
        server.at(DEFAULT, Collection(state.clone())).unwrap();
        server.at(PROMPT, Prompt(state.clone())).unwrap();
        drop(server);
        service.request_name(SERVICE).unwrap();
        Some(Self {
            bus,
            state,
            service,
        })
    }

    fn keyring(&self) -> Keyring {
        Keyring {
            bus: self.bus.bus(),
        }
    }

    /// An entry in another collection.
    fn put_elsewhere(&self, id: Uuid, secret: &str) {
        let object = format!("{OTHER}/1");
        let attributes = attributes(id).into_iter();
        self.state.lock().entries.insert(
            0,
            Entry {
                path: object.clone(),
                label: LABEL.to_owned(),
                attributes: attributes.map(|(name, it)| (name.to_owned(), it)).collect(),
                secret: secret.as_bytes().to_vec(),
            },
        );
        let item = Item(self.state.clone());
        self.service.object_server().at(object, item).unwrap();
    }
}

const ONE: Uuid = Uuid::from_bytes([0xA1; 16]);
const TWO: Uuid = Uuid::from_bytes([0xB2; 16]);

fn secret(text: &str) -> SecretText {
    text.to_owned().into()
}

fn fetch(keyring: &Keyring, id: Uuid) -> Result<Option<String>> {
    let secret = keyring.fetch(id, Asking::Allowed)?;
    Ok(secret.map(|secret| secret.expose().to_owned()))
}

#[test]
fn a_secret_is_kept_replaced_and_deleted() {
    let Some(desktop) = Desktop::start() else {
        return;
    };
    let keyring = desktop.keyring();
    assert_eq!(fetch(&keyring, ONE), Ok(None));
    keyring.store(ONE, &secret("pass wörd €")).unwrap();
    keyring.store(TWO, &secret("another one")).unwrap();
    assert_eq!(fetch(&keyring, ONE), Ok(Some("pass wörd €".to_owned())));
    keyring.store(ONE, &secret("a new one")).unwrap();
    assert_eq!(fetch(&keyring, ONE), Ok(Some("a new one".to_owned())));
    assert_eq!(desktop.state.lock().entries.len(), 2);
    keyring.delete(ONE).unwrap();
    keyring.delete(ONE).unwrap();
    assert_eq!(fetch(&keyring, ONE), Ok(None));
    assert_eq!(fetch(&keyring, TWO), Ok(Some("another one".to_owned())));
    // Nobody had to be asked.
    assert_eq!(desktop.state.lock().prompts, 0);
}

/// The entry says which program it belongs to and nothing else.
#[test]
fn the_entry_tells_nothing() {
    let Some(desktop) = Desktop::start() else {
        return;
    };
    desktop.keyring().store(ONE, &secret("hidden")).unwrap();
    let state = desktop.state.lock();
    let [entry] = &state.entries[..] else {
        panic!("one entry");
    };
    assert_eq!(entry.label, "KeeMesh");
    let expected = [("application", "KeeMesh"), ("target", &"a1".repeat(16))];
    let expected = expected.map(|(name, value)| (name.to_owned(), value.to_owned()));
    assert_eq!(entry.attributes, HashMap::from(expected));
    assert_eq!(state.sessions, ["plain"]);
}

#[test]
fn a_locked_keyring_asks_the_user() {
    let Some(desktop) = Desktop::start() else {
        return;
    };
    let keyring = desktop.keyring();
    keyring.store(ONE, &secret("kept")).unwrap();
    let lock = |reaction| {
        let mut state = desktop.state.lock();
        state.is_locked = true;
        state.reaction = reaction;
        state.prompts = 0;
    };
    let prompts = || desktop.state.lock().prompts;

    lock(Reaction::Opens);
    assert_eq!(fetch(&keyring, ONE), Ok(Some("kept".to_owned())));
    assert_eq!(prompts(), 1);

    // Nobody is there who could be asked.
    lock(Reaction::Opens);
    let quietly = keyring.fetch(ONE, Asking::Never);
    assert_eq!(quietly.unwrap_err(), SecretStoreError::Refused);
    assert_eq!(prompts(), 0);

    lock(Reaction::Dismisses);
    assert_eq!(fetch(&keyring, ONE), Err(SecretStoreError::Refused));
    assert_eq!(prompts(), 1);
    let stored = keyring.store(TWO, &secret("new"));
    assert_eq!(stored, Err(SecretStoreError::Refused));
    assert_eq!(keyring.delete(ONE), Err(SecretStoreError::Refused));
    assert_eq!(desktop.state.lock().entries.len(), 1);

    lock(Reaction::Opens);
    keyring.store(TWO, &secret("new")).unwrap();
    assert_eq!(prompts(), 1);
    lock(Reaction::Opens);
    keyring.delete(ONE).unwrap();
    assert_eq!(prompts(), 1);
    assert_eq!(desktop.state.lock().entries.len(), 1);
}

/// The forms of the messages, as the specification of the service has them. The
/// service of these tests would also understand others.
#[test]
fn the_messages_have_the_form_of_the_specification() {
    let Some(desktop) = Desktop::start() else {
        return;
    };
    let keyring = desktop.keyring();
    keyring.store(ONE, &secret("x")).unwrap();
    let dialogue = Dialogue::begin(&keyring.bus).unwrap();
    let object = desktop.state.lock().entries[0].path.clone();
    let arguments = (path(SESSION),);
    let reply = dialogue.connection.call_method(
        Some(SERVICE),
        object.as_str(),
        Some(OF_ITEM),
        "GetSecret",
        &arguments,
    );
    // Read back, one structure and its parts look the same. So the bytes count: a
    // signature has its length in front and a zero at the end.
    let has_form = |message: &Message, form: &str| {
        let form = [&[u8::try_from(form.len()).unwrap()], form.as_bytes(), &[0]].concat();
        let data = message.data().to_vec();
        data.windows(form.len()).any(|bytes| bytes == form)
    };
    assert!(has_form(&reply.unwrap(), "(oayays)"));
    let created = |body: &(HashMap<&str, Value<'_>>, Wrapped, bool)| {
        let call = Message::method_call(DEFAULT, "CreateItem").unwrap();
        has_form(&call.build(body).unwrap(), "a{sv}(oayays)b")
    };
    let empty: Wrapped = (path("/"), Vec::new(), Vec::new(), String::new());
    assert!(created(&(HashMap::new(), empty, true)));
}

/// The user can say no to the deletion alone.
#[test]
fn a_deletion_that_is_refused_is_no_success() {
    let Some(desktop) = Desktop::start() else {
        return;
    };
    let keyring = desktop.keyring();
    keyring.store(ONE, &secret("kept")).unwrap();
    {
        let mut state = desktop.state.lock();
        state.asks_before_deleting = true;
        state.reaction = Reaction::Dismisses;
    }
    assert_eq!(keyring.delete(ONE), Err(SecretStoreError::Refused));
}

#[test]
fn where_there_is_no_keyring_nothing_is_kept() {
    let missing = Keyring {
        bus: Bus::At("unix:path=/missing/bus".to_owned()),
    };
    let unavailable = SecretStoreError::Unavailable;
    assert_eq!(missing.store(ONE, &secret("x")), Err(unavailable));
    assert_eq!(fetch(&missing, ONE), Err(unavailable));
    assert_eq!(missing.delete(ONE), Err(unavailable));

    // A bus without the service, and a service without a collection.
    let Some(bus) = TestBus::start() else { return };
    let missing = Keyring { bus: bus.bus() };
    assert_eq!(missing.store(ONE, &secret("x")), Err(unavailable));
    assert_eq!(fetch(&missing, ONE), Err(unavailable));
    let Some(desktop) = Desktop::start() else {
        return;
    };
    desktop.state.lock().has_no_collection = true;
    let stored = desktop.keyring().store(ONE, &secret("x"));
    assert_eq!(stored, Err(unavailable));
    assert!(desktop.state.lock().entries.is_empty());
}

/// That is no reason to say that there is none.
#[test]
fn a_keyring_that_is_locked_at_the_last_moment_is_locked() {
    let Some(desktop) = Desktop::start() else {
        return;
    };
    let keyring = desktop.keyring();
    keyring.store(ONE, &secret("kept")).unwrap();
    desktop.state.lock().is_locked_since = true;
    assert_eq!(fetch(&keyring, ONE), Err(SecretStoreError::Refused));
}

/// Otherwise the thread would wait for ever.
#[test]
fn a_keyring_that_ends_while_it_asks_gives_no_answer() {
    let Some(desktop) = Desktop::start() else {
        return;
    };
    let keyring = desktop.keyring();
    keyring.store(ONE, &secret("kept")).unwrap();
    {
        let mut state = desktop.state.lock();
        state.is_locked = true;
        state.reaction = Reaction::Ends;
    }
    assert_eq!(fetch(&keyring, ONE), Err(SecretStoreError::Unavailable));
}

/// Two collections could give two passwords, and the server would get the old one.
#[test]
fn an_old_entry_in_another_collection_goes() {
    let Some(desktop) = Desktop::start() else {
        return;
    };
    let keyring = desktop.keyring();
    desktop.put_elsewhere(ONE, "old");
    assert_eq!(fetch(&keyring, ONE), Ok(Some("old".to_owned())));
    keyring.store(ONE, &secret("new")).unwrap();
    assert_eq!(fetch(&keyring, ONE), Ok(Some("new".to_owned())));
    assert_eq!(desktop.state.lock().entries.len(), 1);
}

/// A program that has no part in it cannot end a prompt.
#[test]
fn only_the_keyring_ends_a_prompt() {
    let Some(desktop) = Desktop::start() else {
        return;
    };
    let stranger = desktop.bus.bus().connect().unwrap();
    let message = |connection: &Connection, object: &str, dismissed: bool| {
        let result = Value::from("");
        let builder = Message::signal(object, OF_PROMPT, "Completed").unwrap();
        let name = connection.unique_name().unwrap().clone();
        let builder = builder.sender(name).unwrap();
        builder.build(&(dismissed, result)).unwrap()
    };
    let call = Message::method_call(PROMPT, "Prompt").unwrap();
    let call = call.build(&("",)).unwrap();
    let service = desktop.service.unique_name().unwrap().clone();
    let reply = Message::method_return(&call.header()).unwrap();
    let reply = reply.sender(service).unwrap().build(&()).unwrap();
    let prompt = path(PROMPT);
    let end = |message: Message| answer(&message, &reply, &prompt);
    let refused = Some(Err(SecretStoreError::Refused));
    assert_eq!(end(message(&stranger, PROMPT, false)), None);
    assert_eq!(end(message(&desktop.service, "/other", false)), None);
    assert_eq!(end(message(&desktop.service, PROMPT, false)), Some(Ok(())));
    assert_eq!(end(message(&desktop.service, PROMPT, true)), refused);
}
