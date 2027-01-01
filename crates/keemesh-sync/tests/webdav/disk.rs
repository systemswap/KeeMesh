//! A server that keeps files in memory, and behaves as it should or not.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Condvar, Mutex},
};

use keemesh_sync::target::{Control, Moment};

use super::{
    server::Server,
    support::{
        control::User,
        http::{Answer, Request, date},
    },
};

/// The folder that exists.
const FOLDER: &str = "/my folder/";

/// The time of the server: 2027-01-31 14:05:59 UTC.
pub(crate) const NOW: i64 = 1_801_404_359;

/// How the server makes the version of a file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Versions {
    #[default]
    Strong,
    /// Weak in the first answers after a write.
    WeakAtFirst(u32),
    Weak,
    None,
    /// Without the quotation marks that belong to it.
    Bare,
    /// The same as long as the size is.
    OfSize,
}

/// What the server does differently from what it should.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Quirks {
    pub(crate) versions: Versions,
    pub(crate) ignores_if_none_match: bool,
    /// Takes every version for the right one, unless its own is weak.
    pub(crate) ignores_if_match: bool,
    pub(crate) ignores_overwrite: bool,
    /// Refuses every write with a version.
    pub(crate) hates_if_match: bool,
    /// Answers as if it had refused, but writes.
    pub(crate) lies_about_conditions: bool,
    /// The same if a file is in the way of another one.
    pub(crate) lies_about_overwrite: bool,
    pub(crate) has_no_move: bool,
    /// Gives a file no name that another one has, whatever the request says.
    pub(crate) never_replaces: bool,
    /// Deletes a folder with everything in it, also if this is not wanted.
    pub(crate) deletes_folders: bool,
    pub(crate) is_read_only: bool,
    /// Takes no file whose name does not end like that of a database.
    pub(crate) demands_extension: bool,
    /// Tells nobody what is in a folder.
    pub(crate) hides_content: bool,
    /// Writes a file while it arrives, and keeps the half of it if the connection ends.
    pub(crate) keeps_halves: bool,
}

struct File {
    content: Vec<u8>,
    number: u32,
    /// How often its properties were asked for.
    looks: u32,
    modified: i64,
}

#[derive(Default)]
pub(crate) struct Disk {
    files: BTreeMap<String, File>,
    /// The paths of the folders below the folder, with a slash at the end.
    pub(crate) folders: BTreeSet<String>,
    pub(crate) quirks: Quirks,
    number: u32,
    /// If it is there, the time goes on as it does for this user.
    pub(crate) clock: Option<User>,
    /// If it is there, it gives the time instead.
    pub(crate) time: Option<Arc<dyn Fn() -> i64 + Send + Sync>>,
}

impl Disk {
    pub(crate) fn new(quirks: Quirks) -> Arc<Mutex<Self>> {
        Arc::new(Mutex::new(Self {
            quirks,
            ..Self::default()
        }))
    }

    /// The time in seconds.
    fn now(&self) -> i64 {
        if let Some(time) = &self.time {
            return time();
        }
        let passed = self.clock.as_ref().map(|user| user.uptime().as_secs());
        NOW + passed.map_or(0, |passed| i64::try_from(passed).unwrap())
    }

    pub(crate) fn put(&mut self, name: &str, content: &[u8]) {
        self.number += 1;
        let file = File {
            content: content.to_vec(),
            number: self.number,
            looks: 0,
            modified: self.now(),
        };
        self.files.insert(name.to_owned(), file);
    }

    pub(crate) fn get(&self, name: &str) -> Option<&[u8]> {
        self.files.get(name).map(|file| file.content.as_slice())
    }

    pub(crate) fn names(&self) -> Vec<&str> {
        self.files.keys().map(String::as_str).collect()
    }

    fn version(&self, file: &File) -> Option<String> {
        let strong = format!("\"{:x}-{}\"", file.content.len(), file.number);
        match self.quirks.versions {
            Versions::Strong => Some(strong),
            Versions::WeakAtFirst(looks) if file.looks > looks => Some(strong),
            Versions::WeakAtFirst(_) | Versions::Weak => Some(format!("W/{strong}")),
            Versions::None => None,
            Versions::Bare => Some(strong.replace('"', "")),
            Versions::OfSize => Some(format!("\"{:x}\"", file.content.len())),
        }
    }

    fn describe(&self, path: &str, file: Option<&File>) -> String {
        let version = file.and_then(|file| self.version(file));
        let version = version.map_or_else(String::new, |version| {
            format!("<d:getetag>{version}</d:getetag>")
        });
        let kind = match file {
            Some(file) => format!(
                "<d:resourcetype/><d:getcontentlength>{}</d:getcontentlength>{version}",
                file.content.len()
            ),
            None => "<d:resourcetype><d:collection/></d:resourcetype>".to_owned(),
        };
        let modified = file.map_or(NOW, |file| file.modified);
        let modified = date(Moment::from_seconds(modified));
        format!(
            "<d:response><d:href>{}</d:href><d:propstat><d:prop>{kind}\
             <d:getlastmodified>{modified}</d:getlastmodified></d:prop>\
             <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
            encoded(path)
        )
    }

    /// Does what the request says.
    pub(crate) fn answer(&mut self, request: &Request) -> Answer {
        let path = decoded(&request.path);
        let Some(name) = path.strip_prefix(FOLDER) else {
            return Answer::new(404);
        };
        match request.method.as_str() {
            "PROPFIND" => self.properties(request, name),
            "GET" => match self.get(name) {
                Some(content) => Answer::new(200).content(content),
                None => Answer::new(404),
            },
            "PUT" => self.write(request, name),
            "MOVE" => self.rename(request, name),
            "DELETE" => self.delete(request, name),
            "MKCOL" => {
                assert!(name.ends_with('/'));
                self.folders.insert(name.to_owned());
                Answer::new(201)
            }
            method => panic!("an unknown method: {method}"),
        }
    }

    fn delete(&mut self, request: &Request, name: &str) -> Answer {
        assert_ne!(name, "", "the folder must not be deleted");
        let folder = format!("{}/", name.trim_end_matches('/'));
        if self.folders.contains(&folder) {
            if request.header("Depth") == Some("0") && !self.quirks.deletes_folders {
                return Answer::new(400);
            }
            self.folders.remove(&folder);
            self.files.retain(|name, _| !name.starts_with(&folder));
            return Answer::new(204);
        }
        assert!(name.ends_with('/') || request.header("Depth") == Some("0"));
        let is_there = self.files.remove(name).is_some();
        Answer::new(if is_there { 204 } else { 404 })
    }

    fn properties(&mut self, request: &Request, name: &str) -> Answer {
        let text = String::from_utf8(request.content.clone()).unwrap();
        // Without a content everything is asked for (RFC 4918, section 9.1).
        assert!(text.is_empty() || text.contains("propfind") && text.contains("getetag"));
        let mut items = String::new();
        if self.quirks.hides_content && request.header("Depth") == Some("1") {
            return Answer::new(403);
        }
        if name.is_empty() || self.folders.contains(name) {
            items += &self.describe(&format!("{FOLDER}{name}"), None);
            if request.header("Depth") == Some("1") {
                let is_in = |path: &str| {
                    let rest = path.strip_prefix(name).map(|it| it.trim_end_matches('/'));
                    rest.is_some_and(|rest| !rest.is_empty() && !rest.contains('/'))
                };
                for path in self.folders.iter().filter(|path| is_in(path)) {
                    items += &self.describe(&format!("{FOLDER}{path}"), None);
                }
                for (path, file) in self.files.iter().filter(|(path, _)| is_in(path)) {
                    items += &self.describe(&format!("{FOLDER}{path}"), Some(file));
                }
            }
        } else if name.ends_with('/') {
            return Answer::new(404);
        } else {
            assert_eq!(request.header("Depth"), Some("0"));
            let Some(file) = self.files.get_mut(name) else {
                return Answer::new(404);
            };
            file.looks += 1;
            items += &self.describe(&format!("{FOLDER}{name}"), self.files.get(name));
        }
        list_at(self.now(), &items)
    }

    fn write(&mut self, request: &Request, name: &str) -> Answer {
        let old = self.files.get(name);
        if self.quirks.is_read_only || self.quirks.demands_extension && !name.ends_with(".kdbx") {
            return Answer::new(403);
        }
        let mut holds = true;
        if let Some(condition) = request.header("If-None-Match") {
            assert_eq!(condition, "*");
            holds &= old.is_none() || self.quirks.ignores_if_none_match;
        }
        if let Some(condition) = request.header("If-Match") {
            assert!(condition.starts_with('"'), "{condition}");
            // A weak version is never the right one (RFC 9110, section 13.1.1).
            let version = old.and_then(|old| self.version(old));
            let is_weak = version.as_ref().is_some_and(|it| it.starts_with("W/"));
            let is_right = version.as_deref() == Some(condition);
            holds &= is_right || (self.quirks.ignores_if_match && !is_weak);
            holds &= !self.quirks.hates_if_match;
        }
        let is_new = old.is_none();
        if holds || self.quirks.lies_about_conditions {
            self.put(name, &request.content);
        }
        Answer::new(match (holds, is_new) {
            (false, _) => 412,
            (true, true) => 201,
            (true, false) => 204,
        })
    }

    fn rename(&mut self, request: &Request, name: &str) -> Answer {
        if self.quirks.has_no_move {
            return Answer::new(405);
        }
        let host = request.header("Host").unwrap();
        let destination = request.header("Destination").unwrap();
        let (scheme, destination) = destination.split_once("://").unwrap();
        assert!(matches!(scheme, "http" | "https"));
        let destination = destination.strip_prefix(host).unwrap();
        let destination = decoded(destination);
        let new = destination.strip_prefix(FOLDER).unwrap();
        assert_ne!(new, "");
        let keeps = match request.header("Overwrite") {
            Some("T") => false,
            Some("F") => true,
            other => panic!("Overwrite: {other:?}"),
        };
        let is_there = self.files.contains_key(new);
        if !self.files.contains_key(name) {
            return Answer::new(404);
        }
        if is_there && self.quirks.never_replaces {
            return Answer::new(409);
        }
        let holds = !(keeps && is_there) || self.quirks.ignores_overwrite;
        if holds || self.quirks.lies_about_overwrite {
            let file = self.files.remove(name).unwrap();
            self.files.insert(new.to_owned(), file);
        }
        Answer::new(match (holds, is_there) {
            (false, _) => 412,
            (true, true) => 204,
            (true, false) => 201,
        })
    }
}

/// A server with these files.
pub(crate) fn serve(disk: &Arc<Mutex<Disk>>) -> Server {
    let disk = Arc::clone(disk);
    let turns = Turns::default();
    Server::new(None, move |visit| {
        let _turn = turns.wait(visit.number);
        let keeps_halves = disk.lock().unwrap().quirks.keeps_halves;
        if let Some((request, is_whole)) = visit.arrived_at(keeps_halves) {
            let answer = disk.lock().unwrap().answer(&request);
            if is_whole {
                answer.send(&mut *visit.stream);
            }
        }
    })
}

/// Lets a server take one connection after the other, in the order in which they come.
/// Whoever ends one in its middle and looks at once sees what the server has made of it.
#[derive(Default)]
pub(crate) struct Turns {
    /// How many connections are over.
    over: Mutex<usize>,
    next: Condvar,
}

/// The turn of one connection. It is over when this goes.
pub(crate) struct Turn<'a>(&'a Turns);

impl Turns {
    /// Waits until this connection is the next one.
    pub(crate) fn wait(&self, number: usize) -> Turn<'_> {
        let over = self.over.lock().unwrap();
        drop(self.next.wait_while(over, |over| *over != number).unwrap());
        Turn(self)
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        *self.0.over.lock().unwrap() += 1;
        self.0.next.notify_all();
    }
}

/// An answer with these items.
pub(crate) fn list(items: &str) -> Answer {
    list_at(NOW, items)
}

fn list_at(now: i64, items: &str) -> Answer {
    let document = format!(
        "<?xml version=\"1.0\"?>\n<d:multistatus xmlns:d=\"DAV:\">{items}</d:multistatus>\n"
    );
    Answer::new(207)
        .with("Content-Type", "application/xml; charset=\"utf-8\"")
        .with("Date", date(Moment::from_seconds(now)))
        .content(document)
}

pub(crate) fn decoded(path: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = path;
    while let Some(c) = rest.chars().next() {
        if c == '%' {
            bytes.push(u8::from_str_radix(&rest[1..3], 16).unwrap());
            rest = &rest[3..];
        } else {
            assert!(c.is_ascii_graphic(), "{path}");
            bytes.push(rest.as_bytes()[0]);
            rest = &rest[1..];
        }
    }
    String::from_utf8(bytes).unwrap()
}

/// Encodes only what has to be, unlike the client.
pub(crate) fn encoded(path: &str) -> String {
    let bytes = path.bytes().map(|byte| match byte {
        b'%' | b'&' | b'<' | b'"' | b'?' | b'#' | 0..=0x20 | 0x7F.. => format!("%{byte:02x}"),
        byte => char::from(byte).to_string(),
    });
    bytes.collect()
}
