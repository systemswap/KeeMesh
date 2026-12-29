//! The address of a file on a server.

use core::fmt;
use std::net::IpAddr;

use super::names;
use crate::address::{Host, Resource, authority, decode};

/// The port of SMB without NetBIOS.
const PORT: u16 = 445;

/// The address of a database on a server, for example
/// `\\192.168.1.10\home\Drive\Private.kdbx`.
///
/// `Debug` shows nothing of it (SEC-43).
#[derive(Clone, PartialEq, Eq)]
pub struct Address {
    host: Host,
    port: u16,
    share: String,
    /// The names of the folders on the way to the file.
    folder: Vec<String>,
    /// The name of the file.
    name: String,
}

impl Address {
    /// Reads the address of a file as a person writes it: in the notation of
    /// Windows, with either kind of slash, or as `smb://…`, where what is encoded
    /// with a percent sign is decoded.
    ///
    /// Returns `None` if it is none, if it has no share or no file, or if a name
    /// in it is not possible on every server, such as one with a dot at the end.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if let Some((scheme, rest)) = text.split_once("://") {
            let mut pieces = rest.split('/');
            let server = pieces.next()?;
            let pieces: Option<Vec<String>> = pieces
                .map(|piece| String::from_utf8(decode(piece)).ok())
                .collect();
            return scheme
                .eq_ignore_ascii_case("smb")
                .then(|| Self::new(server, pieces?))?;
        }
        let rest = text.strip_prefix(['\\', '/'])?.strip_prefix(['\\', '/'])?;
        let mut pieces = rest.split(['\\', '/']).map(str::to_owned);
        let server = pieces.next()?;
        Self::new(&server, pieces.collect())
    }

    /// The address of the file with this path in a share. Nothing in it is
    /// decoded. The path can have either kind of slash.
    ///
    /// Returns `None` as [`Address::parse`] does.
    #[must_use]
    pub fn of_file(server: &str, share: &str, path: &str) -> Option<Self> {
        let path = path.split(['\\', '/']).map(str::to_owned);
        Self::new(server, [share.to_owned()].into_iter().chain(path).collect())
    }

    /// The address of another file on the same server. The first piece of `path` is
    /// the share, the others lead to the folder.
    ///
    /// Returns `None` if there is no share or if one of the names is none.
    #[must_use]
    pub fn of_file_at(&self, path: &[String], name: &str) -> Option<Self> {
        let (share, folder) = path.split_first()?;
        let mut names = path.iter().map(String::as_str).chain([name]);
        names.all(names::is_name).then(|| Self {
            share: share.clone(),
            folder: folder.to_vec(),
            name: name.to_owned(),
            ..self.clone()
        })
    }

    fn new(server: &str, pieces: Vec<String>) -> Option<Self> {
        // A slash at the end stands for a folder. The others that are too many do
        // no harm.
        if pieces.last()?.is_empty() {
            return None;
        }
        let mut pieces = pieces.into_iter();
        let share = pieces.next()?;
        let mut folder: Vec<String> = pieces.filter(|piece| !piece.is_empty()).collect();
        let name = folder.pop()?;
        let is_right = |name: &String| names::is_name(name);
        if !is_right(&share) || !is_right(&name) || !folder.iter().all(is_right) {
            return None;
        }
        let (host, port) = authority(server)?;
        Some(Self {
            host,
            port: port.unwrap_or(PORT),
            share,
            folder,
            name,
        })
    }

    /// The whole address in the notation of Windows, as [`Address::parse`] reads it.
    /// It is only for the user of this device (SEC-43).
    #[must_use]
    pub fn shown(&self) -> String {
        let host = match &self.host {
            Host::Name(name) => name.clone(),
            Host::Number(IpAddr::V4(number)) => number.to_string(),
            Host::Number(IpAddr::V6(number)) => format!("[{number}]"),
        };
        let port = if self.port == PORT {
            String::new()
        } else {
            format!(":{}", self.port)
        };
        let names = [&self.share].into_iter().chain(&self.folder);
        let names = names.chain([&self.name]).map(|name| format!("\\{name}"));
        format!("\\\\{host}{port}{}", names.collect::<String>())
    }

    /// The name of the file.
    #[must_use]
    pub fn file_name(&self) -> &str {
        &self.name
    }

    pub(super) fn port(&self) -> u16 {
        self.port
    }

    /// The number of the host, or its name if that has to be looked up first.
    pub(super) fn host(&self) -> Result<IpAddr, &str> {
        self.host.number()
    }

    pub(super) fn share(&self) -> &str {
        &self.share
    }

    /// The path of a file or folder in the share. `None` if a name is not one of a
    /// file in the folder.
    pub(super) fn path(&self, resource: Resource<'_>) -> Option<String> {
        let name = match resource {
            Resource::Folder => None,
            Resource::Database => Some(self.name.as_str()),
            Resource::Beside(name) => Some(name),
        };
        names::path(self.folder.iter().map(String::as_str).chain(name))
    }
}

impl fmt::Debug for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Address").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything that an address consists of.
    fn parts(address: &Address) -> String {
        let host = match address.host() {
            Ok(number) => number.to_string(),
            Err(name) => format!("name {name}"),
        };
        let path = address.path(Resource::Database).unwrap();
        format!("{host}|{}|{}|{path}", address.port(), address.share())
    }

    #[test]
    fn addresses_of_files() {
        for (text, expected) in [
            (
                r"\\192.168.1.10\home\Drive\Private.kdbx",
                r"192.168.1.10|445|home|Drive\Private.kdbx",
            ),
            ("//nas/family/a.kdbx", "name nas|445|family|a.kdbx"),
            (
                r" \\NAS.local\My Share\a\b c\Müsli.kdbx ",
                r"name nas.local|445|My Share|a\b c\Müsli.kdbx",
            ),
            (r"\\nas\x\\a\\\b.kdbx", r"name nas|445|x|a\b.kdbx"),
            (r"\\nas:1445\x\a.kdbx", "name nas|1445|x|a.kdbx"),
            (r"\\[fe80::1]\x\a.kdbx", "fe80::1|445|x|a.kdbx"),
            // Nothing is decoded here.
            (r"\\nas\x\50%25.kdbx", "name nas|445|x|50%25.kdbx"),
            (
                "SMB://nas:1445/My%20Share/M%c3%bcsli/50%25%.kdbx",
                r"name nas|1445|My Share|Müsli\50%%.kdbx",
            ),
            ("smb://[::1]:446/x//a.kdbx", "::1|446|x|a.kdbx"),
        ] {
            let address = Address::parse(text).unwrap();
            assert_eq!(parts(&address), expected, "{text}");
            // What is shown and kept is the same address.
            let shown = address.shown();
            assert!(shown.starts_with(r"\\"), "{shown}");
            assert_eq!(Address::parse(&shown), Some(address), "{shown}");
        }
        let address = Address::of_file("nas", "My Share", "a/b\\50%25.kdbx").unwrap();
        assert_eq!(parts(&address), r"name nas|445|My Share|a\b\50%25.kdbx");
    }

    #[test]
    fn what_is_no_address_of_a_file() {
        for text in [
            "",
            "nas",
            r"\nas\x\a.kdbx",
            r"nas\x\a.kdbx",
            r"\\",
            r"\\nas",
            r"\\nas\",
            r"\\nas\x",
            r"\\nas\x\",
            r"\\nas\x\folder\",
            r"\\\x\a.kdbx",
            r"\\nas\\a\a.kdbx",
            r"\\nas\x\..\a.kdbx",
            r"\\nas\..\x\a.kdbx",
            r"\\nas\x\.\a.kdbx",
            r"\\nas\x\folder.\a.kdbx",
            r"\\nas\x\folder \a.kdbx",
            r"\\nas\x\a.kdbx:stream",
            r"\\nas\C:\a.kdbx",
            r"\\nas\x\a?.kdbx",
            // The way of Windows around its own rules.
            r"\\?\C:\a.kdbx",
            r"\\.\x\a.kdbx",
            "smb:/nas/x/a.kdbx",
            "smb://nas/x",
            "smb://nas/x/",
            "smb:///x/a.kdbx",
            // The name and the password have their own place.
            "smb://user:secret@nas/x/a.kdbx",
            "smb://nas/x/a%2Fb.kdbx",
            "smb://nas/x/%2E%2E/a.kdbx",
            "smb://nas/x/a%5Cb.kdbx",
            "smb://nas/x/a%00.kdbx",
            "smb://nas/x/%FF.kdbx",
            "https://nas/x/a.kdbx",
            "file://nas/x/a.kdbx",
        ] {
            assert_eq!(Address::parse(text), None, "{text}");
        }
        for (server, share, path) in [
            ("nas", "", "a.kdbx"),
            ("nas", "x", ""),
            ("nas", "x", "folder/"),
            ("nas", "x/y", "a.kdbx"),
            ("nas", "x", "../a.kdbx"),
            ("nas/x", "x", "a.kdbx"),
            ("", "x", "a.kdbx"),
        ] {
            assert_eq!(Address::of_file(server, share, path), None);
        }
    }

    #[test]
    fn paths_of_files_beside_the_database() {
        let address = Address::parse(r"\\nas\x\folder\a.kdbx").unwrap();
        let path = |resource| address.path(resource);
        assert_eq!(path(Resource::Folder).as_deref(), Some("folder"));
        assert_eq!(path(Resource::Beside("b")).as_deref(), Some(r"folder\b"));
        for name in ["", ".", "..", r"..\b", "b/c", "b.", "b:c"] {
            assert_eq!(path(Resource::Beside(name)), None, "{name}");
        }
        // The share itself is the folder.
        let address = Address::parse(r"\\nas\x\a.kdbx").unwrap();
        assert_eq!(address.path(Resource::Folder).as_deref(), Some(""));
    }

    #[test]
    fn debug_output_shows_nothing() {
        let address = Address::parse(r"\\nas\share\folder\a.kdbx").unwrap();
        assert_eq!(format!("{address:?}"), "Address { .. }");
    }
}
