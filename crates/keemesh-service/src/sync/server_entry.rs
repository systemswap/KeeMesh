//! What the user types to set up a central file on a server (9.4).

use std::path::Path;

use keemesh_core::secret::SecretText;
use keemesh_sync::{
    smb,
    tls::Trust,
    webdav::{self, Route},
};

use super::{
    Addresses, Expected, ServerKind, ServerPlace,
    server_setup::{ServerSetup, UserFolder},
};
use crate::file_name;

/// The part that Nextcloud and ownCloud have in all their addresses.
const CLOUD: &str = "/remote.php";

/// What separates folders. In a share, people write both.
const SEPARATORS: [char; 2] = ['/', '\\'];

/// The place of a file as long as nobody has chosen one. Nothing asks for it.
const NO_FILE: &str = "KeeMesh.kdbx";

/// What the user has typed.
#[derive(Debug, Clone, Default)]
pub struct ServerEntry {
    /// The address of the server, for example `https://192.168.1.10:5006`. Without
    /// a scheme it is an encrypted one. It can also be the whole address of the
    /// file, if there is no path.
    pub address: String,
    /// Another address of the same server, or nothing (NET-03).
    pub other_address: String,
    /// Where the file is on the server. For a share it begins with the name of the
    /// share.
    pub path: String,
    /// The name with which the program signs in.
    pub user: String,
}

/// A field of [`ServerEntry`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryField {
    /// [`ServerEntry::address`].
    Address,
    /// [`ServerEntry::other_address`].
    OtherAddress,
    /// [`ServerEntry::path`].
    Path,
    /// [`ServerEntry::user`].
    User,
}

/// What is wrong with an entry. Nothing was sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryProblem {
    /// The field that has to be corrected.
    pub field: EntryField,
    /// A stable name for the user interface to translate.
    pub code: &'static str,
    /// What the text has to name, such as characters of the file name.
    pub detail: String,
}

impl EntryProblem {
    fn new(field: EntryField, code: &'static str) -> Self {
        Self {
            field,
            code,
            detail: String::new(),
        }
    }
}

type Result<T> = core::result::Result<T, EntryProblem>;

impl ServerEntry {
    /// Reads the entry. Nothing is sent.
    ///
    /// A new file gets the extension of a database if it has none, and its name has
    /// to be possible on every device (DB-11).
    ///
    /// # Errors
    ///
    /// The first thing that has to be corrected.
    pub fn read(&self, kind: ServerKind, expected: Expected) -> Result<ServerSetup> {
        self.demand_address()?;
        let path = self.path_for(expected)?;
        let (place, folders) = self.places(kind, &path)?;
        Ok(ServerSetup::new(
            self.clone(),
            place,
            folders,
            Some(expected),
        ))
    }

    /// Reads only how the server is reached and who signs in. The file is chosen
    /// afterwards, see [`ServerSetup::browse`]. Nothing is sent.
    ///
    /// # Errors
    ///
    /// The first thing that has to be corrected.
    pub fn read_server(&self, kind: ServerKind) -> Result<ServerSetup> {
        self.demand_address()?;
        let path = match kind {
            ServerKind::Smb => format!("share/{NO_FILE}"),
            _ => NO_FILE.to_owned(),
        };
        let places = self.places(kind, &path).map_err(|problem| {
            // The path is all right, so it is what stands behind the server.
            let is_path = problem.field == EntryField::Path;
            if is_path {
                EntryProblem::new(EntryField::Address, "setup-address")
            } else {
                problem
            }
        });
        let (place, folders) = places?;
        Ok(ServerSetup::new(self.clone(), place, folders, None))
    }

    /// Whether the address already leads to a file, so that there is nothing to
    /// choose.
    #[must_use]
    pub fn has_file_in_address(&self) -> bool {
        self.path.trim().is_empty() && is_database(self.address.trim())
    }

    /// The folder in which the typed path lies, for [`ServerBrowser::begin`]. It
    /// begins where the lists of the server begin.
    ///
    /// [`ServerBrowser::begin`]: super::ServerBrowser::begin
    #[must_use]
    pub fn folder(&self, kind: ServerKind) -> Vec<String> {
        let separators = match kind {
            ServerKind::Smb => &SEPARATORS[..],
            _ => &['/'],
        };
        // A share can also be a part of the address.
        let address = self.address.trim();
        let address = address.split_once("://").map_or(address, |(_, rest)| rest);
        let address = address.trim_start_matches(separators);
        let address = address.split_once(separators).map(|(_, rest)| rest);
        let address = address.filter(|_| kind == ServerKind::Smb);
        let path = self.path.trim().rsplit_once(separators);
        let folders = [address, path.map(|(folder, _)| folder)];
        let names = folders
            .into_iter()
            .flatten()
            .flat_map(|it| it.split(separators));
        let names = names.filter(|name| !name.is_empty());
        names.map(str::to_owned).collect()
    }

    fn demand_address(&self) -> Result<()> {
        if self.address.trim().is_empty() {
            let problem = EntryProblem::new(EntryField::Address, "setup-address-missing");
            return Err(problem);
        }
        Ok(())
    }

    /// The place of the file with this path. For Nextcloud and ownCloud also the
    /// places in which it can be.
    fn places(&self, kind: ServerKind, path: &str) -> Result<(ServerPlace, Vec<Vec<UserFolder>>)> {
        let user = self.user.trim();
        if user.is_empty() {
            return Err(EntryProblem::new(EntryField::User, "setup-user-missing"));
        }
        let nothing = SecretText::from(String::new());
        let is_possible = match kind {
            ServerKind::Smb => smb::Login::new(user, nothing).is_some(),
            ServerKind::WebDav => webdav::Login::new(user.to_owned(), nothing).is_some(),
            // Here the name is a part of the path as well.
            ServerKind::Nextcloud | ServerKind::OwnCloud => {
                let is_login = webdav::Login::new(user.to_owned(), nothing).is_some();
                is_login && !user.contains('/') && !matches!(user, "." | "..")
            }
        };
        if !is_possible {
            return Err(EntryProblem::new(EntryField::User, "setup-user"));
        }
        let mut texts = vec![(EntryField::Address, self.address.trim())];
        let other = self.other_address.trim();
        if !other.is_empty() {
            texts.push((EntryField::OtherAddress, other));
        }
        let mut folders = Vec::new();
        let addresses = match kind {
            ServerKind::Smb => {
                let read = |(field, text)| share(field, text, path);
                Addresses::Smb(texts.into_iter().map(read).collect::<Result<_>>()?)
            }
            ServerKind::WebDav => {
                let read = |(field, text)| Ok(route(web_address(field, text, path)?));
                Addresses::WebDav(texts.into_iter().map(read).collect::<Result<_>>()?)
            }
            ServerKind::Nextcloud | ServerKind::OwnCloud => {
                let mut roots = vec![format!("remote.php/dav/files/{user}")];
                if kind == ServerKind::OwnCloud {
                    // The one of older servers.
                    roots.push("remote.php/webdav".to_owned());
                }
                for root in roots {
                    let read = |(field, text)| user_folder(field, text, &root, path);
                    let all: Result<Vec<_>> = texts.iter().copied().map(read).collect();
                    folders.push(all?);
                }
                let first = folders.first().into_iter().flatten();
                Addresses::WebDav(
                    first
                        .map(|it: &UserFolder| route(it.file.clone()))
                        .collect(),
                )
            }
        };
        if let Addresses::WebDav(routes) = &addresses {
            let is_encrypted = |route: &Route| route.address.is_encrypted();
            // Whoever blocks the encrypted one on the way would get the password
            // over the other one.
            if routes.iter().any(is_encrypted) && !routes.iter().all(is_encrypted) {
                return Err(EntryProblem::new(
                    EntryField::OtherAddress,
                    "setup-mixed-encryption",
                ));
            }
        }
        let place = ServerPlace {
            kind,
            addresses,
            user: user.to_owned(),
            secret: None,
            allows_unencrypted: false,
            allows_readable_password: false,
            allows_old_versions: false,
        };
        Ok((place, folders))
    }

    /// The path of the file, or nothing if it is a part of the address.
    fn path_for(&self, expected: Expected) -> Result<String> {
        let wrong = |code| Err(EntryProblem::new(EntryField::Path, code));
        let path = self.path.trim();
        let name = path.rsplit(SEPARATORS).next().unwrap_or_default();
        if path.is_empty() {
            return if self.has_file_in_address() {
                Ok(String::new())
            } else {
                wrong("setup-path-missing")
            };
        }
        if name.is_empty() {
            return wrong("setup-path-is-folder");
        }
        if expected == Expected::Database {
            return Ok(path.to_owned());
        }
        let folder = path.strip_suffix(name).unwrap_or_default();
        Ok(format!("{folder}{}", name_for_new(name)?))
    }
}

/// The name of a new file with its extension, if it is possible on every device
/// (DB-11).
pub(super) fn name_for_new(name: &str) -> Result<String> {
    let name = file_name::with_extension(name.into());
    let name = name.to_string_lossy().into_owned();
    file_name::check_text(&name).map_err(|problem| EntryProblem {
        field: EntryField::Path,
        code: problem.code(),
        detail: problem.detail(),
    })?;
    Ok(name)
}

fn is_database(file: &str) -> bool {
    let extension = Path::new(file).extension();
    extension.is_some_and(|extension| extension.eq_ignore_ascii_case("kdbx"))
}

/// The way to a file before anything is known about it.
fn route(address: webdav::Address) -> Route {
    Route {
        address,
        trust: Trust::Authorities,
        checks_versions: false,
        writes_in_place: false,
    }
}

/// The address with its scheme. Without one it is encrypted.
fn with_scheme(text: &str) -> String {
    if text.contains("://") {
        text.to_owned()
    } else {
        format!("https://{text}")
    }
}

/// The address of the file at a WebDAV server.
fn web_address(field: EntryField, text: &str, path: &str) -> Result<webdav::Address> {
    let server = with_scheme(text);
    let found = if path.is_empty() {
        webdav::Address::parse(&server)
    } else {
        webdav::Address::of_file(&server, path)
    };
    // The address is all right if another file can be there.
    let is_server = webdav::Address::of_file(&server, "a").is_some();
    found.ok_or(if is_server {
        EntryProblem::new(EntryField::Path, "setup-path")
    } else {
        EntryProblem::new(field, "setup-address")
    })
}

/// The file in the folder that Nextcloud or ownCloud has for a user (NET-18).
fn user_folder(field: EntryField, text: &str, root: &str, path: &str) -> Result<UserFolder> {
    // Both show the whole address in their settings, and people copy it.
    let server = text.split(CLOUD).next().unwrap_or_default();
    let server = server.trim_end_matches('/');
    if path.is_empty() {
        return Err(EntryProblem::new(EntryField::Path, "setup-path-missing"));
    }
    let name = path.rsplit('/').next().unwrap_or_default();
    Ok(UserFolder {
        file: web_address(field, server, &format!("{root}/{path}"))?,
        probe: web_address(field, server, &format!("{root}/{name}"))?,
    })
}

/// The file in a share. The path begins with the name of the share.
fn share(field: EntryField, text: &str, path: &str) -> Result<smb::Address> {
    let wrong = EntryProblem::new(field, "setup-address");
    if path.is_empty() {
        return smb::Address::parse(text).ok_or(wrong);
    }
    let server = match text.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("smb") => rest,
        Some(_) => return Err(wrong),
        None => text,
    };
    let server = server.trim_matches(['\\', '/']);
    // The share may also be a part of the address, as other programs show it.
    let (server, path) = match server.split_once(['\\', '/']) {
        Some((server, folder)) => (server, format!("{folder}/{path}")),
        None => (server, path.to_owned()),
    };
    if smb::Address::of_file(server, "a", "a").is_none() {
        return Err(wrong);
    }
    let path = path.trim_start_matches(['\\', '/']);
    let (share, file) = path
        .split_once(['\\', '/'])
        .ok_or_else(|| EntryProblem::new(EntryField::Path, "setup-share-missing"))?;
    smb::Address::of_file(server, share, file)
        .ok_or_else(|| EntryProblem::new(EntryField::Path, "setup-path"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(
        kind: ServerKind,
        address: &str,
        path: &str,
        expected: Expected,
    ) -> core::result::Result<String, String> {
        let entry = ServerEntry {
            address: address.to_owned(),
            path: path.to_owned(),
            user: " maria ".to_owned(),
            ..ServerEntry::default()
        };
        let setup = entry.read(kind, expected);
        setup.map(|setup| setup.place().shown()).map_err(problem)
    }

    fn problem(problem: EntryProblem) -> String {
        format!("{:?} {}{}", problem.field, problem.code, problem.detail)
    }

    fn ok(text: &str) -> core::result::Result<String, String> {
        Ok(text.to_owned())
    }

    fn err(text: &str) -> core::result::Result<String, String> {
        Err(text.to_owned())
    }

    #[test]
    fn webdav_addresses() {
        for (address, path, expected) in [
            (
                "https://192.168.1.10:5006",
                "/home/Our file.kdbx",
                ok("https://192.168.1.10:5006/home/Our file.kdbx"),
            ),
            // Encrypted, unless the user wants it otherwise.
            (" nas:5006 ", "a/b.kdbx", ok("https://nas:5006/a/b.kdbx")),
            ("http://nas:5005/", "b.kdbx", ok("http://nas:5005/b.kdbx")),
            ("https://nas/a/b.kdbx", "", ok("https://nas/a/b.kdbx")),
            ("https://nas/a", "", err("Path setup-path-missing")),
            ("https://nas", "/a/", err("Path setup-path-is-folder")),
            ("https://nas", "a/../b.kdbx", err("Path setup-path")),
            ("", "a.kdbx", err("Address setup-address-missing")),
            ("ftp://nas", "a.kdbx", err("Address setup-address")),
            ("https://x:y@nas", "a.kdbx", err("Address setup-address")),
            (r"\\nas\a", "a.kdbx", err("Address setup-address")),
        ] {
            let found = read(ServerKind::WebDav, address, path, Expected::Database);
            assert_eq!(found, expected, "{address} {path}");
        }
    }

    #[test]
    fn addresses_of_shares() {
        for (address, path, expected) in [
            ("nas", "home/a/b.kdbx", ok(r"\\nas\home\a\b.kdbx")),
            (
                r"\\10.0.0.1\",
                r"\home\b.kdbx",
                ok(r"\\10.0.0.1\home\b.kdbx"),
            ),
            (
                "smb://nas:1445/",
                "/My Share/b",
                ok(r"\\nas:1445\My Share\b"),
            ),
            (r"\\nas\home\b.kdbx", "", ok(r"\\nas\home\b.kdbx")),
            ("nas", "", err("Path setup-path-missing")),
            ("nas", "b.kdbx", err("Path setup-share-missing")),
            ("nas/share", "a/b.kdbx", ok("\\\\nas\\share\\a\\b.kdbx")),
            ("\\\\nas\\share\\", "b.kdbx", ok("\\\\nas\\share\\b.kdbx")),
            ("nas", "home/a?/b.kdbx", err("Path setup-path")),
            ("https://nas", "home/b.kdbx", err("Address setup-address")),
        ] {
            let found = read(ServerKind::Smb, address, path, Expected::Database);
            assert_eq!(found, expected, "{address} {path}");
        }
    }

    #[test]
    fn the_path_at_nextcloud_is_known() {
        let expected = ok("https://example.org/cloud/remote.php/dav/files/maria/Family/a.kdbx");
        for address in [
            "https://example.org/cloud",
            "example.org/cloud/",
            "https://example.org/cloud/remote.php/dav/files/maria/",
            "https://example.org/cloud/remote.php/webdav",
        ] {
            for kind in [ServerKind::Nextcloud, ServerKind::OwnCloud] {
                let found = read(kind, address, "/Family/a.kdbx", Expected::Database);
                assert_eq!(found, expected, "{address}");
            }
        }
        // The name is encoded, whatever is in it.
        let entry = ServerEntry {
            address: "https://nas".to_owned(),
            path: "a.kdbx".to_owned(),
            user: "maria k?@example.org".to_owned(),
            ..ServerEntry::default()
        };
        let setup = entry
            .read(ServerKind::Nextcloud, Expected::Database)
            .unwrap();
        let Addresses::WebDav(routes) = &setup.place().addresses else {
            panic!("this is WebDAV");
        };
        let url = "https://nas/remote.php/dav/files/maria%20k%3F%40example.org/a.kdbx";
        assert_eq!(routes[0].address.to_url(), url);
        for user in ["a/b", "..", "a:b", "a\nb"] {
            let entry = ServerEntry {
                user: user.to_owned(),
                ..entry.clone()
            };
            let found = entry.read(ServerKind::Nextcloud, Expected::Database);
            assert_eq!(found.map_err(problem).err().unwrap(), "User setup-user");
        }
    }

    #[test]
    fn a_new_file_has_a_name_for_every_system() {
        for (path, expected) in [
            ("a/New", ok("https://nas/a/New.kdbx")),
            ("a/New.kdbx", ok("https://nas/a/New.kdbx")),
            ("a/N:w?.kdbx", err("Path file-name-characters: ?")),
            ("a/CON.kdbx", err("Path file-name-reservedCON")),
        ] {
            let found = read(ServerKind::WebDav, "nas", path, Expected::Nothing);
            assert_eq!(found, expected, "{path}");
        }
        // One that is there already is opened in any case.
        let found = read(ServerKind::WebDav, "nas", "N:w", Expected::Database);
        assert_eq!(found, ok("https://nas/N:w"));
    }

    /// Whoever blocks one address must not get the password over the other one.
    #[test]
    fn two_addresses_have_the_same_encryption() {
        let entry = |other: &str| ServerEntry {
            address: "https://nas".to_owned(),
            other_address: other.to_owned(),
            path: "a.kdbx".to_owned(),
            user: "maria".to_owned(),
        };
        let read = |other: &str| {
            let setup = entry(other).read(ServerKind::WebDav, Expected::Database);
            setup.map_err(problem)
        };
        assert!(read(" ").is_ok());
        assert!(read("example.org:5006").is_ok());
        let mixed = "OtherAddress setup-mixed-encryption";
        assert_eq!(read("http://nas").err().unwrap(), mixed);
        assert_eq!(read("x y").err().unwrap(), "OtherAddress setup-address");
    }
}
