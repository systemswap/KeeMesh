//! The way of a device to a target through a real connection.
//!
//! On the one side is the WebDAV target of the program, on the other side a small
//! server that reads the request, lets the world carry it out and writes the
//! answer. What goes wrong in the play goes wrong in the connection here: it
//! ends in the middle, or the answer is an error. The result has to be the same
//! as without a network.

use std::{
    io::Write,
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{Arc, LazyLock},
    time::Duration,
};

use keemesh_core::crypto::Progress;
use keemesh_sync::{
    target::{Attributes, Control, Listed, Listing, Look, Moment, Result, TargetError},
    tls::{CertificateFingerprint, Trust},
    webdav::{Address, Login, Route, WebDav},
};
use rustls::ServerConfig;
use sha2::Digest;

use crate::{
    connection::{Connection, Link, Protocol, Trouble},
    server::{Condition, DATABASE, Request},
    stage::World,
    support::{
        certificate::{Identity, Text, Version},
        http::{self, Answer, Stream, date, encrypted, read_request},
        nowhere::Nowhere,
        rng::Rng,
        waking::wake,
    },
};

/// The folder at the server, as the client has to write it.
const FOLDER: &str = "/family%20files/";

/// What the client sends to say that a call is over.
const END: &[u8; 3] = b"END";

/// All servers have the same certificate. To make one takes some time.
static IDENTITY: LazyLock<Identity> = LazyLock::new(|| Identity::alone(&Text::default()));
static ENCRYPTION: LazyLock<Arc<ServerConfig>> = LazyLock::new(|| IDENTITY.server(Version::Tls13));

/// Whether all plays of this run should use real connections, not only those made
/// for it.
pub(crate) fn is_asked_for() -> bool {
    std::env::var_os("KEEMESH_OVER_HTTP").is_some()
}

/// A user who does nothing. The time stands still: a server that has nothing to say
/// ends the connection here and is never silent.
pub(crate) struct Calm;

impl keemesh_core::crypto::Control for Calm {
    fn is_cancelled(&self) -> bool {
        false
    }

    fn progress(&self, _: Progress) {}
}

impl Control for Calm {
    fn now(&self) -> Moment {
        panic!("a target does not need the time")
    }

    fn uptime(&self) -> Duration {
        Duration::ZERO
    }

    fn pause(&self, _: Duration) {
        panic!("a target does not wait")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoginKind {
    None,
    Basic,
    Digest,
}

pub(crate) struct Wire {
    listener: TcpListener,
    /// The way to an address without anybody behind it.
    nowhere: (WebDav, Nowhere),
    target: WebDav,
    is_encrypted: bool,
    login: LoginKind,
}

/// What came out at the server's side.
pub(crate) enum Told {
    /// No request has arrived.
    Nothing,
    Look(Option<Look>),
    Content(Vec<u8>),
    Listing(Listing),
    Done,
    Failed(TargetError),
}

/// A result that can be compared with what the server has told.
pub(crate) trait Outcome {
    fn is(&self, told: &Told) -> bool;
}

impl Outcome for Option<Look> {
    fn is(&self, told: &Told) -> bool {
        match (self, told) {
            (None, Told::Look(None)) => true,
            (Some(one), Told::Look(Some(other))) => {
                let is_weak = |look: &Look| look.attributes.version.as_ref().map(|it| it.is_weak);
                one.attributes.is_same(&other.attributes)
                    && one.clock == other.clock
                    && is_weak(one) == is_weak(other)
            }
            _ => false,
        }
    }
}

impl Outcome for Vec<u8> {
    fn is(&self, told: &Told) -> bool {
        matches!(told, Told::Content(content) if content == self)
    }
}

impl Outcome for Listing {
    fn is(&self, told: &Told) -> bool {
        matches!(told, Told::Listing(listing) if listing == self)
    }
}

impl Outcome for () {
    fn is(&self, told: &Told) -> bool {
        matches!(told, Told::Done)
    }
}

impl Wire {
    pub(crate) fn new(rng: &mut Rng, link: Link) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let is_encrypted = rng.below(4) == 0;
        let login = rng.one_of(&[LoginKind::None, LoginKind::Basic, LoginKind::Digest]);
        let target = |address: SocketAddr| {
            let scheme = if is_encrypted { "https" } else { "http" };
            let route = Route {
                address: Address::of_file(
                    &format!("{scheme}://{address}/"),
                    &format!("family files/{DATABASE}"),
                )
                .unwrap(),
                trust: if is_encrypted {
                    Trust::Exactly(fingerprint())
                } else {
                    Trust::Authorities
                },
                checks_versions: link.protocol == Protocol::WebDav,
                writes_in_place: link.writes_in_place,
            };
            let login = (login != LoginKind::None)
                .then(|| Login::new("somebody".to_owned(), "secret".to_owned().into()).unwrap());
            WebDav::new(vec![route], login)
                .unwrap()
                .with_readable_password()
        };
        let nowhere = Nowhere::new();
        Self {
            target: target(listener.local_addr().unwrap()),
            nowhere: (target(nowhere.address()), nowhere),
            listener,
            is_encrypted,
            login,
        }
    }

    /// Carries out one call. The client is in a thread of its own, and this one is
    /// the server.
    pub(crate) fn call<R: Outcome + Send>(
        &mut self,
        model: &mut Connection<'_>,
        world: &mut World,
        trouble: Option<Trouble>,
        act: impl FnOnce(&mut WebDav) -> Result<R> + Send,
    ) -> Result<R> {
        // Only without a connection it is certain that a change was not sent.
        if trouble == Some(Trouble::Fails(TargetError::NotReachable)) {
            let result = act(&mut self.nowhere.0);
            if result.as_ref().err() != Some(&TargetError::NotReachable) {
                world.fail("a server that is not there has answered".to_owned());
            }
            return result;
        }
        let address = self.listener.local_addr().unwrap();
        let (listener, target) = (&self.listener, &mut self.target);
        let is_change = world.calls.last().unwrap().1.changes_something();
        let mut end = Server {
            is_encrypted: self.is_encrypted,
            is_change,
            login: self.login,
            told: Told::Nothing,
        };
        let result = std::thread::scope(|scope| {
            let client = scope.spawn(move || {
                let _end = TellsTheEnd(address);
                act(target)
            });
            loop {
                let (stream, _) = listener.accept().unwrap();
                if is_end(&stream) {
                    break;
                }
                end.serve(stream, model, world, trouble);
            }
            client.join().unwrap()
        });
        let is_right = match (&result, &end.told) {
            (Ok(result), told) => result.is(told),
            (Err(error), Told::Failed(told)) => error == told,
            _ => false,
        };
        if !is_right {
            let error = result.as_ref().err();
            world.fail(format!("the network has changed a result: {error:?}"));
        }
        result
    }
}

/// Tells the server that the client is ready, also after a panic. It would wait for
/// ever otherwise.
struct TellsTheEnd(SocketAddr);

impl Drop for TellsTheEnd {
    fn drop(&mut self) {
        wake(self.0).write_all(END).unwrap();
    }
}

fn is_end(stream: &TcpStream) -> bool {
    let mut start = [0; 3];
    while let Ok(1..3) = stream.peek(&mut start) {
        std::thread::yield_now();
    }
    start == *END
}

fn fingerprint() -> CertificateFingerprint {
    let sum = sha2::Sha256::digest(&IDENTITY.certificate);
    let text: String = sum.iter().map(|byte| format!("{byte:02x}")).collect();
    CertificateFingerprint::parse(&text).unwrap()
}

/// The server during one call.
struct Server {
    is_encrypted: bool,
    is_change: bool,
    login: LoginKind,
    told: Told,
}

impl Server {
    fn serve(
        &mut self,
        stream: TcpStream,
        model: &mut Connection<'_>,
        world: &mut World,
        trouble: Option<Trouble>,
    ) {
        stream.set_nodelay(true).unwrap();
        let mut stream: Box<dyn Stream> = if self.is_encrypted {
            Box::new(encrypted(stream, &ENCRYPTION))
        } else {
            Box::new(stream)
        };
        let stream = &mut *stream;
        if trouble == Some(Trouble::Lost) && self.login == LoginKind::None && self.is_change {
            // It does not even arrive as a whole.
            let count = 1 + world.rng.below(100);
            stream.read_exact(&mut vec![0; count]).unwrap();
            self.told = Told::Failed(TargetError::Unknown);
            return;
        }
        let request = read_request(stream).expect("a whole request");
        let refuses = trouble == Some(Trouble::Fails(TargetError::SignInRefused));
        let Some(is_signed) = self.check_login(&request) else {
            return self.challenge().send(stream);
        };
        if refuses && (is_signed || self.login == LoginKind::None) {
            self.told = Told::Failed(TargetError::SignInRefused);
            return self.challenge().send(stream);
        }
        let answer = self.answer(&request, model, world, trouble);
        match answer {
            Some(answer) => answer.send(stream),
            // Nobody learns what has happened: the answer is cut off or says
            // that the server does not know it either.
            None => {
                let status = world.rng.one_of(&[201, 500, 502, 503, 504, 202, 207, 408]);
                let mut bytes = Answer::new(status).bytes();
                if status == 201 {
                    bytes.truncate(world.rng.below(bytes.len()));
                }
                let _ = stream.write_all(&bytes);
            }
        }
    }

    /// Whether the request says who sends it. `None` if it should and does not.
    fn check_login(&self, request: &http::Request) -> Option<bool> {
        let header = request.header("Authorization");
        match self.login {
            LoginKind::None => {
                assert_eq!(header, None);
                Some(false)
            }
            LoginKind::Basic => {
                assert!(header.is_none_or(|it| it == "Basic c29tZWJvZHk6c2VjcmV0"));
                header.map(|_| true)
            }
            LoginKind::Digest => {
                assert!(header.is_none_or(|it| it.starts_with("Digest username=\"somebody\"")));
                header.map(|_| true)
            }
        }
    }

    fn challenge(&self) -> Answer {
        Answer::new(401).with(
            "WWW-Authenticate",
            match self.login {
                LoginKind::Digest => "Digest realm=\"x\", nonce=\"y\", qop=\"auth\"",
                _ => "Basic realm=\"x\"",
            },
        )
    }

    /// Lets the world do what the request says. `None` if there is no answer.
    fn answer(
        &mut self,
        request: &http::Request,
        model: &mut Connection<'_>,
        world: &mut World,
        trouble: Option<Trouble>,
    ) -> Option<Answer> {
        let name = name_in(&request.path);
        let method = request.method.as_str();
        if (method, name.as_str()) == ("PROPFIND", "") && request.header("Depth") == Some("0") {
            // Only to find out whether the folder is there.
            return Some(list(&folder(), None));
        }
        assert!(matches!(self.told, Told::Nothing), "a second request");
        let change = match method {
            "PROPFIND" if name.is_empty() => {
                let listing = model.list_all(world, trouble);
                return Some(self.tell(listing.map(in_whole_seconds), |listing| {
                    let items = listing.items.iter().map(listed);
                    let items = folder() + &items.collect::<String>();
                    (list(&items, listing.clock), Told::Listing(listing))
                }));
            }
            "PROPFIND" => {
                let look = model.look_at(world, &name, trouble);
                return Some(self.tell(look, |look| {
                    let answer = match &look {
                        Some(look) => list(&looked(&name, &look.attributes), look.clock),
                        None => Answer::new(404),
                    };
                    (answer, Told::Look(look))
                }));
            }
            "GET" => {
                let content = model.load_from(world, &name, trouble);
                return Some(self.tell(content, |content| {
                    let answer = Answer::new(200).content(content.clone());
                    (answer, Told::Content(content))
                }));
            }
            "PUT" => {
                let missing = request.header("If-None-Match");
                let version = request.header("If-Match");
                Request::Write {
                    name,
                    content: Arc::new(request.content.clone()),
                    condition: match (missing, version) {
                        (Some("*"), None) => Condition::IfMissing,
                        (None, Some(version)) => Condition::IfVersion(version.to_owned()),
                        (None, None) => Condition::Overwrite,
                        other => panic!("{other:?}"),
                    },
                }
            }
            "MOVE" => {
                let destination = request.header("Destination").unwrap();
                let start = destination.find(FOLDER).unwrap();
                Request::Rename {
                    from: name,
                    to: name_in(&destination[start..]),
                    replaces: match request.header("Overwrite") {
                        Some("T") => true,
                        Some("F") => false,
                        other => panic!("{other:?}"),
                    },
                }
            }
            "DELETE" => {
                assert_ne!(name, "");
                Request::Delete { name }
            }
            other => panic!("{other}"),
        };
        let result = model.send(world, change, trouble);
        if result == Err(TargetError::Unknown) {
            self.told = Told::Failed(TargetError::Unknown);
            return None;
        }
        let status = world.rng.one_of(&[200, 201, 204]);
        Some(self.tell(result, |()| (Answer::new(status), Told::Done)))
    }

    /// Notes what the client has to hear, and writes it.
    fn tell<T>(&mut self, result: Result<T>, write: impl FnOnce(T) -> (Answer, Told)) -> Answer {
        let (answer, told) = match result {
            Ok(result) => write(result),
            Err(error) => {
                let (status, error) = match error {
                    TargetError::NotAllowed => (403, error),
                    TargetError::Missing => (404, error),
                    TargetError::Changed => (412, error),
                    TargetError::Refused => (400, error),
                    TargetError::Full if self.is_change => (507, error),
                    // No answer to a question says this.
                    TargetError::Full => (507, TargetError::Refused),
                    other => panic!("{other}"),
                };
                (Answer::new(status), Told::Failed(error))
            }
        };
        self.told = told;
        answer
    }
}

/// The name of a file from its address.
fn name_in(path: &str) -> String {
    let name = path.strip_prefix(FOLDER).expect("something in the folder");
    let mut bytes = Vec::new();
    let mut rest = name.bytes();
    while let Some(byte) = rest.next() {
        bytes.push(if byte == b'%' {
            let digits = [rest.next().unwrap(), rest.next().unwrap()];
            u8::from_str_radix(str::from_utf8(&digits).unwrap(), 16).unwrap()
        } else {
            byte
        });
    }
    String::from_utf8(bytes).unwrap()
}

/// The time of a file has no fractions of a second in WebDAV.
fn in_whole_seconds(mut listing: Listing) -> Listing {
    for item in &mut listing.items {
        let time = item.modified.unwrap();
        item.modified = Some(Moment::from_seconds(time.seconds()));
    }
    listing
}

fn list(items: &str, clock: Option<Moment>) -> Answer {
    let answer = Answer::new(207).content(format!(
        "<?xml version=\"1.0\"?><D:multistatus xmlns:D=\"DAV:\">{items}</D:multistatus>"
    ));
    match clock {
        Some(clock) => answer.with("Date", date(clock)),
        None => answer,
    }
}

fn item(name: &str, properties: &str) -> String {
    format!(
        "<D:response><D:href>{FOLDER}{}</D:href><D:propstat><D:prop>{properties}</D:prop>\
         <D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>",
        name.replace('%', "%25").replace(' ', "%20")
    )
}

fn folder() -> String {
    item("", "<D:resourcetype><D:collection/></D:resourcetype>")
}

fn looked(name: &str, attributes: &Attributes) -> String {
    let mut properties = String::from("<D:resourcetype/>");
    if let Some(size) = attributes.size {
        properties += &format!("<D:getcontentlength>{size}</D:getcontentlength>");
    }
    if let Some(time) = attributes.modified {
        properties += &format!("<D:getlastmodified>{}</D:getlastmodified>", date(time));
    }
    if let Some(version) = &attributes.version {
        let mark = if version.is_weak { "W/" } else { "" };
        properties += &format!("<D:getetag>{mark}{}</D:getetag>", version.value);
    }
    item(name, &properties)
}

fn listed(file: &Listed) -> String {
    let attributes = Attributes {
        size: file.size,
        modified: file.modified,
        changed: None,
        id: None,
        version: None,
    };
    looked(&file.name, &attributes)
}
