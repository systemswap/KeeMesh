//! The dialogs of the desktop, by the "XDG Desktop Portal".
//!
//! A portal is a service on the session bus (D-Bus) that every desktop
//! provides. It shows the dialog that belongs to the desktop, so no toolkit
//! becomes part of the program.
//!
//! A call returns at once with the name of a *request*. The answer comes later
//! as the signal `Response` of this request. The request ends when the
//! connection does, so the connection lives until the answer is there.

use std::{
    collections::HashMap,
    ffi::OsString,
    io,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    time::Duration,
};

use zbus::{
    MatchRule, Message,
    blocking::{Connection, MessageIterator, connection, fdo::DBusProxy},
    message::Type,
    zvariant::{OwnedObjectPath, OwnedValue, Value},
};

use crate::{DialogRequest, FileDialog, FileFilter};

const SERVICE: &str = "org.freedesktop.portal.Desktop";
const OBJECT: &str = "/org/freedesktop/portal/desktop";
const REQUEST: &str = "org.freedesktop.portal.Request";
const FILE_CHOOSER: &str = "org.freedesktop.portal.FileChooser";
const OPEN_URI: &str = "org.freedesktop.portal.OpenURI";

/// How long the service may take to accept a request. It may have to be
/// started first. The answer of the user can take as long as it wants.
const PATIENCE: Duration = Duration::from_secs(30);

/// The kind of pattern in a filter: a name with place holders.
const PATTERN: u32 = 0;

/// Options of a request, by their names.
type Options<'a> = HashMap<&'static str, Value<'a>>;

/// What the user has decided.
enum Answer {
    Given(HashMap<String, OwnedValue>),
    Cancelled,
}

/// The dialogs of the desktop.
#[derive(Debug, Default)]
pub(crate) struct Portal {
    /// The address of the bus. `None` is the one of the session.
    bus: Option<String>,
}

impl FileDialog for Portal {
    fn open_file(&self, request: &DialogRequest) -> io::Result<Option<PathBuf>> {
        self.choose("OpenFile", request, options(request))
    }

    fn save_file(&self, request: &DialogRequest) -> io::Result<Option<PathBuf>> {
        let mut options = options(request);
        if let Some(name) = &request.file_name {
            options.insert("current_name", name.as_str().into());
        }
        self.choose("SaveFile", request, options)
    }
}

impl Portal {
    /// Asks the desktop to open an address and waits until the user has
    /// chosen a program for it, if there is a choice.
    pub(super) fn open_address(&self, address: &str) -> io::Result<()> {
        let answer = self.ask(OPEN_URI, "OpenURI", address, Options::new());
        answer.map(|_| ())
    }

    fn choose(
        &self,
        method: &str,
        request: &DialogRequest,
        options: Options,
    ) -> io::Result<Option<PathBuf>> {
        let answer = self.ask(FILE_CHOOSER, method, &request.title, options)?;
        let Answer::Given(results) = answer else {
            return Ok(None);
        };
        let addresses = results.into_iter().find(|(name, _)| name == "uris");
        let addresses = addresses.and_then(|(_, value)| Vec::<String>::try_from(value).ok());
        let first = addresses.unwrap_or_default().into_iter().next();
        let path = first.and_then(|address| path_of(&address));
        // A file that is not on this computer has no path.
        path.map(Some)
            .ok_or_else(|| io::ErrorKind::Unsupported.into())
    }

    /// Sends a request and waits for the answer. `subject` is the title or the
    /// address, whichever the method has as its second argument.
    fn ask(
        &self,
        interface: &str,
        method: &str,
        subject: &str,
        options: Options,
    ) -> io::Result<Answer> {
        let connection = self.connect().map_err(error)?;
        // Before the call, so that an answer without delay is not missed.
        listen(&connection).map_err(error)?;
        let messages = MessageIterator::from(&connection);
        // No parent: the dialog is a window of its own.
        let arguments = ("", subject, options);
        let reply = connection
            .call_method(Some(SERVICE), OBJECT, Some(interface), method, &arguments)
            .map_err(error)?;
        let request: OwnedObjectPath = reply.body().deserialize().map_err(error)?;
        for message in messages {
            let message = message.map_err(error)?;
            if let Some(answer) = answer(&message, &reply, &request) {
                return answer;
            }
        }
        Err(io::ErrorKind::ConnectionAborted.into())
    }

    fn connect(&self) -> zbus::Result<Connection> {
        let builder = match &self.bus {
            Some(address) => connection::Builder::address(address.as_str())?,
            None => connection::Builder::session()?,
        };
        builder.method_timeout(PATIENCE).build()
    }
}

/// The options that both dialogs have in common.
fn options(request: &DialogRequest) -> Options<'_> {
    let mut options = Options::new();
    if !request.filters.is_empty() {
        let filters: Vec<_> = request.filters.iter().map(filter).collect();
        options.insert("filters", filters.into());
    }
    if let Some(folder) = &request.folder {
        options.insert("current_folder", bytes_with_end(folder).into());
    }
    options
}

fn filter(filter: &FileFilter) -> (&str, Vec<(u32, &str)>) {
    let patterns = filter.patterns.iter();
    let patterns = patterns.map(|pattern| (PATTERN, pattern.as_str()));
    (&filter.name, patterns.collect())
}

/// A path as the portal wants it: bytes with a zero at the end.
fn bytes_with_end(path: &Path) -> Vec<u8> {
    let mut bytes = path.as_os_str().as_bytes().to_vec();
    bytes.push(0);
    bytes
}

/// Tells the bus which signals are wanted: the answers, and the news that the
/// service has ended, after which no answer comes any more.
fn listen(connection: &Connection) -> zbus::Result<()> {
    let bus = DBusProxy::new(connection)?;
    let answers = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(SERVICE)?
        .interface(REQUEST)?
        .member("Response")?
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

/// The answer to a request, if `message` is one or says that none will come.
/// `reply` comes from the service, so its sender tells the service from every
/// other program on the bus.
fn answer(
    message: &Message,
    reply: &Message,
    request: &OwnedObjectPath,
) -> Option<io::Result<Answer>> {
    let header = message.header();
    if header.message_type() != Type::Signal {
        return None;
    }
    let member = header.member()?.as_str();
    let service = reply.header();
    let service = service.sender()?;
    if member == "NameOwnerChanged" {
        let (_, _, new): (String, String, String) = message.body().deserialize().ok()?;
        return (new != service.as_str()).then(|| Err(io::ErrorKind::ConnectionAborted.into()));
    }
    let is_ours = member == "Response"
        && header.sender() == Some(service)
        && header.path().map(|path| path.as_str()) == Some(request.as_str());
    if !is_ours {
        return None;
    }
    let (code, results): (u32, HashMap<String, OwnedValue>) =
        match message.body().deserialize().map_err(error) {
            Ok(body) => body,
            Err(error) => return Some(Err(error)),
        };
    Some(match code {
        0 => Ok(Answer::Given(results)),
        1 => Ok(Answer::Cancelled),
        // The dialog has ended in some other way.
        _ => Err(io::ErrorKind::ConnectionAborted.into()),
    })
}

/// The path in an address such as `file:///folder/a%20b`. A path is bytes, so
/// nothing here has to be text.
fn path_of(address: &str) -> Option<PathBuf> {
    let rest = address.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    if !rest.starts_with('/') {
        return None;
    }
    let mut path = Vec::with_capacity(rest.len());
    let mut bytes = rest.bytes();
    while let Some(byte) = bytes.next() {
        path.push(if byte == b'%' {
            let digit = |byte: u8| char::from(byte).to_digit(16);
            let (high, low) = (digit(bytes.next()?)?, digit(bytes.next()?)?);
            u8::try_from(high * 16 + low).ok()?
        } else {
            byte
        });
    }
    // No path contains a zero.
    (!path.contains(&0)).then(|| PathBuf::from(OsString::from_vec(path)))
}

/// Keeps the kind of an error and drops its text, which can contain a path.
#[allow(clippy::needless_pass_by_value)]
fn error(error: zbus::Error) -> io::Error {
    match error {
        zbus::Error::InputOutput(error) => error.kind().into(),
        // There is a bus, but no portal, or one without this dialog.
        zbus::Error::MethodError(..) | zbus::Error::Address(_) => io::ErrorKind::Unsupported.into(),
        _ => io::ErrorKind::Other.into(),
    }
}

#[cfg(test)]
mod tests;
