//! The address of a file on a server, and the addresses in its answers.
//!
//! A path is kept as the bytes that it stands for, one piece for every folder.
//! Two addresses that are written in different ways can be compared then, and
//! an address that is sent is always written in the same way.

use core::fmt;
use std::net::IpAddr;

use rustls::pki_types::ServerName;

use crate::address::{Host, Resource, authority, decode};

/// The address of a database on a server, for example
/// `https://192.168.1.10:5006/Family/Drive/Private.kdbx`.
///
/// `Debug` shows nothing of it (SEC-43).
#[derive(Clone, PartialEq, Eq)]
pub struct Address {
    is_encrypted: bool,
    host: Host,
    port: u16,
    /// The names of the folders on the way to the file.
    folder: Vec<Vec<u8>>,
    /// The name of the file.
    name: Vec<u8>,
}

/// Where an address in an answer points.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Location {
    /// To the folder of the database.
    Folder,
    /// To something with this name that lies directly in the folder.
    Inside(Vec<u8>),
    /// To something else, or to nothing that makes sense.
    Elsewhere,
}

impl Address {
    /// Reads the address of a file as a person or a browser writes it. What is
    /// encoded in it with a percent sign is decoded.
    ///
    /// Returns `None` if it is none, if it is the one of a folder, or if it has a
    /// part that has no meaning here: a name and password, a query, a fragment.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (server, path) = split(text)?;
        if path.contains(['?', '#']) || path.ends_with('/') {
            return None;
        }
        Self::new(server, path.split('/').map(decode))
    }

    /// The address of the file with this path on a server. The path is written as
    /// the server shows it, and nothing in it is encoded.
    ///
    /// The address of the server can have a path of its own, which comes first.
    /// Returns `None` as [`Address::parse`] does.
    #[must_use]
    pub fn of_file(server: &str, path: &str) -> Option<Self> {
        let (server, start) = split(server)?;
        if start.contains(['?', '#']) || path.ends_with('/') {
            return None;
        }
        let start = start.split('/').map(decode);
        let path = path.split('/').map(|name| name.as_bytes().to_vec());
        Self::new(server, start.chain(path))
    }

    fn new(server: Server<'_>, path: impl Iterator<Item = Vec<u8>>) -> Option<Self> {
        let mut folder: Vec<Vec<u8>> = path.filter(|name| !name.is_empty()).collect();
        if !folder.iter().all(|name| is_name(name)) {
            return None;
        }
        let name = folder.pop()?;
        let (host, port) = authority(server.authority)?;
        let is_encrypted = server.is_encrypted;
        Some(Self {
            is_encrypted,
            host,
            port: port.unwrap_or(default_port(is_encrypted)),
            folder,
            name,
        })
    }

    /// The address of another file on the same server. `folder` leads to it from the
    /// folder of this one, each piece as one name.
    ///
    /// Returns `None` if one of the names is none.
    #[must_use]
    pub fn of_file_below(&self, folder: &[String], name: &str) -> Option<Self> {
        let names = folder.iter().map(String::as_str).chain([name]);
        let names: Vec<Vec<u8>> = names.map(|name| name.as_bytes().to_vec()).collect();
        if !names.iter().all(|name| is_name(name)) {
            return None;
        }
        let mut folder = self.folder.clone();
        folder.extend(names);
        let name = folder.pop()?;
        Some(Self {
            folder,
            name,
            ..self.clone()
        })
    }

    /// Whether the connection is encrypted. If not, the name and the password of
    /// the user can be read on the way (NET-11).
    #[must_use]
    pub fn is_encrypted(&self) -> bool {
        self.is_encrypted
    }

    /// The whole address, as [`Address::parse`] reads it.
    #[must_use]
    pub fn to_url(&self) -> String {
        // The database always has a name.
        self.url(Resource::Database).unwrap_or_default()
    }

    /// The address as a person reads it: without anything encoded. It is only for
    /// the user of this device (SEC-43).
    #[must_use]
    pub fn shown(&self) -> String {
        let scheme = if self.is_encrypted { "https" } else { "http" };
        let names = self.folder.iter().chain([&self.name]);
        let names = names.map(|name| format!("/{}", String::from_utf8_lossy(name)));
        format!(
            "{scheme}://{}{}",
            self.authority(),
            names.collect::<String>()
        )
    }

    /// The name of the file, as far as it is text.
    #[must_use]
    pub fn file_name(&self) -> String {
        String::from_utf8_lossy(&self.name).into_owned()
    }

    pub(super) fn port(&self) -> u16 {
        self.port
    }

    /// The number of the host, or its name if that has to be looked up first.
    pub(super) fn host(&self) -> Result<IpAddr, &str> {
        self.host.number()
    }

    /// The name that a certificate has to be issued for.
    pub(super) fn server_name(&self) -> Option<ServerName<'static>> {
        match &self.host {
            Host::Number(number) => Some(ServerName::from(*number)),
            Host::Name(name) => ServerName::try_from(name.clone()).ok(),
        }
    }

    /// The host and the port, if it is not the usual one.
    pub(super) fn authority(&self) -> String {
        let host = match &self.host {
            Host::Name(name) => name.clone(),
            Host::Number(IpAddr::V4(number)) => number.to_string(),
            Host::Number(IpAddr::V6(number)) => format!("[{number}]"),
        };
        if self.port == default_port(self.is_encrypted) {
            host
        } else {
            format!("{host}:{}", self.port)
        }
    }

    /// The path of a file or folder, encoded. `None` if a name is not one of a
    /// file in the folder: an empty one would stand for the folder itself.
    pub(super) fn path(&self, resource: Resource<'_>) -> Option<String> {
        let mut path = String::from("/");
        for name in &self.folder {
            encode(name, &mut path);
            path.push('/');
        }
        match resource {
            Resource::Folder => {}
            Resource::Database => encode(&self.name, &mut path),
            Resource::Beside(name) if !name.is_empty() && is_name(name.as_bytes()) => {
                encode(name.as_bytes(), &mut path);
            }
            Resource::Beside(_) => return None,
        }
        Some(path)
    }

    /// The whole address of a file or folder. `None` as in [`Address::path`].
    pub(super) fn url(&self, resource: Resource<'_>) -> Option<String> {
        let scheme = if self.is_encrypted { "https" } else { "http" };
        let path = self.path(resource)?;
        Some(format!("{scheme}://{}{path}", self.authority()))
    }

    /// Finds out where an address in an answer points (RFC 4918, section 8.3).
    ///
    /// Only the path counts. A server behind another one often names itself by
    /// its inner address. That does no harm: nothing is ever sent to an address
    /// from an answer, only the name of the file is taken from it.
    pub(super) fn locate(&self, address: &str) -> Location {
        let address = address.trim_matches(|c: char| c.is_ascii_whitespace());
        if address.is_empty() || address.contains(['?', '#']) {
            return Location::Elsewhere;
        }
        // An address that begins with two slashes is not allowed. Where one turns
        // up, a server has put a path together carelessly, so it is read as a path.
        let path = match split(address) {
            Some((_, path)) => path,
            None if address.contains("://") => return Location::Elsewhere,
            None => address,
        };
        let start = if path.starts_with('/') || path.is_empty() {
            Vec::new()
        } else {
            self.folder.clone()
        };
        let path = path.split('/').map(decode);
        let path = path.filter(|name| !name.is_empty() && name != b".");
        let whole: Vec<Vec<u8>> = start.into_iter().chain(path).collect();
        match whole.strip_prefix(self.folder.as_slice()) {
            Some([]) => Location::Folder,
            Some([name]) if is_name(name) => Location::Inside(name.clone()),
            _ => Location::Elsewhere,
        }
    }

    /// Whether an address in an answer is the one of this file or folder.
    pub(super) fn is_at(&self, resource: Resource<'_>, address: &str) -> bool {
        match (resource, self.locate(address)) {
            (Resource::Folder, Location::Folder) => true,
            (Resource::Database, Location::Inside(name)) => name == self.name,
            (Resource::Beside(file), Location::Inside(name)) => name == file.as_bytes(),
            _ => false,
        }
    }
}

impl fmt::Debug for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Address")
            .field("is_encrypted", &self.is_encrypted)
            .finish_non_exhaustive()
    }
}

/// The start of an address.
#[derive(Clone, Copy)]
struct Server<'a> {
    is_encrypted: bool,
    authority: &'a str,
}

fn default_port(is_encrypted: bool) -> u16 {
    if is_encrypted { 443 } else { 80 }
}

/// Splits an address into the server and the path. `None` if it does not begin
/// with `http://` or `https://`.
fn split(text: &str) -> Option<(Server<'_>, &str)> {
    let (scheme, rest) = text.trim().split_once("://")?;
    let is_encrypted = match scheme {
        scheme if scheme.eq_ignore_ascii_case("https") => true,
        scheme if scheme.eq_ignore_ascii_case("http") => false,
        _ => return None,
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at_checked(end)?;
    Some((
        Server {
            is_encrypted,
            authority,
        },
        path,
    ))
}

/// Whether these bytes can be the name of a file or folder. The names of the
/// folder itself and of the one above it are none.
fn is_name(name: &[u8]) -> bool {
    !matches!(name, b"" | b"." | b"..") && !name.iter().any(|byte| matches!(byte, b'/' | 0))
}

/// Appends a name with every byte encoded that is not certain to stay as it is
/// (RFC 3986, section 2.3).
fn encode(name: &[u8], path: &mut String) {
    const DIGITS: [char; 16] = [
        '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'A', 'B', 'C', 'D', 'E', 'F',
    ];
    let digit = |value: u8| DIGITS.get(usize::from(value)).copied().unwrap_or('0');
    for &byte in name {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            path.push(char::from(byte));
        } else {
            path.extend(['%', digit(byte >> 4), digit(byte & 0x0F)]);
        }
    }
}

#[cfg(test)]
mod tests;
