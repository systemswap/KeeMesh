//! A server on this computer that does what a test wants.

use std::{
    io::Read as _,
    net::{SocketAddr, TcpListener},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
};

use keemesh_sync::{
    tls::Trust,
    webdav::{Address, Login, Route, WebDav},
};
use rustls::ServerConfig;

use super::support::{
    http::{Answer, Request, Stream, encrypted, read_head, read_request},
    nowhere::Nowhere,
    waking::wake,
};

/// The database of the tests. The path has something in it that has to be
/// encoded.
pub(crate) const PATH: &str = "/my folder/a b.kdbx";
pub(crate) const FOLDER: &str = "/my%20folder/";
pub(crate) const FILE: &str = "/my%20folder/a%20b.kdbx";

/// What has arrived at a server.
#[derive(Default)]
struct Log {
    requests: Mutex<Vec<Request>>,
    connections: AtomicUsize,
    is_over: AtomicBool,
}

pub(crate) struct Server {
    address: SocketAddr,
    is_encrypted: bool,
    log: Arc<Log>,
}

/// One connection of a client.
pub(crate) struct Visit<'a> {
    pub(crate) stream: Box<dyn Stream>,
    /// The number of the connection, from 0 on.
    pub(crate) number: usize,
    /// The port of the client.
    pub(crate) port: u16,
    log: &'a Log,
}

impl Visit<'_> {
    /// Reads a whole request and notes it. `None` if the connection ends before.
    pub(crate) fn request(&mut self) -> Option<Request> {
        let request = read_request(&mut *self.stream)?;
        self.log.requests.lock().unwrap().push(request.clone());
        Some(request)
    }

    /// Reads what arrives of a request, and tells whether that is all of it. Only a
    /// whole one is noted. `None` if the connection ends in its head.
    pub(crate) fn arrived(&mut self) -> Option<(Request, bool)> {
        let mut request = read_head(&mut *self.stream)?;
        let length = request.header("Content-Length");
        let length = length.map_or(0, |length| length.parse().unwrap());
        // After an error everything is there that came before it.
        let content = &mut request.content;
        let _ = (&mut *self.stream).take(length).read_to_end(content);
        let is_whole = u64::try_from(request.content.len()) == Ok(length);
        if is_whole {
            self.log.requests.lock().unwrap().push(request.clone());
        }
        Some((request, is_whole))
    }

    /// The same, but half a request only counts if the server keeps the halves of files
    /// and it is about one.
    pub(crate) fn arrived_at(&mut self, keeps_halves: bool) -> Option<(Request, bool)> {
        let arrived = self.arrived();
        arrived.filter(|(request, is_whole)| *is_whole || keeps_halves && request.method == "PUT")
    }
}

impl Server {
    /// A server that does the same with every connection. When `act` is over, the
    /// connection is closed.
    pub(crate) fn new(
        encryption: Option<Arc<ServerConfig>>,
        act: impl Fn(&mut Visit<'_>) + Send + Sync + 'static,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let log = Arc::new(Log::default());
        let is_encrypted = encryption.is_some();
        let (act, shared) = (Arc::new(act), Arc::clone(&log));
        thread::spawn(move || {
            loop {
                let accepted = listener.accept();
                if shared.is_over.load(Ordering::SeqCst) {
                    break;
                }
                // Windows counts it as an error if the client has gone by now. The next
                // one is served all the same.
                let Ok((stream, client)) = accepted else {
                    continue;
                };
                stream.set_nodelay(true).unwrap();
                let number = shared.connections.fetch_add(1, Ordering::SeqCst);
                let (act, log) = (Arc::clone(&act), Arc::clone(&shared));
                let encryption = encryption.clone();
                thread::spawn(move || {
                    let stream: Box<dyn Stream> = match &encryption {
                        Some(config) => Box::new(encrypted(stream, config)),
                        None => Box::new(stream),
                    };
                    act(&mut Visit {
                        stream,
                        number,
                        port: client.port(),
                        log: &log,
                    });
                });
            }
        });
        Self {
            address,
            is_encrypted,
            log,
        }
    }

    /// A server that reads every request to its end and gives an answer.
    pub(crate) fn answering(answer: impl Fn(&Request) -> Answer + Send + Sync + 'static) -> Self {
        Self::new(None, move |visit| {
            if let Some(request) = visit.request() {
                answer(&request).send(&mut *visit.stream);
            }
        })
    }

    pub(crate) fn port(&self) -> u16 {
        self.address.port()
    }

    pub(crate) fn address(&self, path: &str) -> Address {
        let scheme = if self.is_encrypted { "https" } else { "http" };
        let server = format!("{scheme}://127.0.0.1:{}", self.address.port());
        Address::of_file(&server, path).unwrap()
    }

    /// The way to the database at this server. It is trusted to check versions.
    pub(crate) fn route(&self, trust: Trust) -> Route {
        Route {
            address: self.address(PATH),
            trust,
            checks_versions: true,
            writes_in_place: true,
        }
    }

    /// The database at this server.
    pub(crate) fn target(&self) -> WebDav {
        target(vec![self.route(Trust::Authorities)], None)
    }

    pub(crate) fn target_for(&self, login: Login) -> WebDav {
        target(vec![self.route(Trust::Authorities)], Some(login))
    }

    /// The requests that have arrived as a whole.
    pub(crate) fn requests(&self) -> Vec<Request> {
        self.log.requests.lock().unwrap().clone()
    }

    /// The methods of all these requests.
    pub(crate) fn methods(&self) -> Vec<String> {
        let requests = self.requests().into_iter();
        requests.map(|request| request.method).collect()
    }

    pub(crate) fn connections(&self) -> usize {
        self.log.connections.load(Ordering::SeqCst)
    }

    /// Ends the server. As long as the result exists, nobody else gets its
    /// address.
    pub(crate) fn end(self) -> Nowhere {
        let address = self.address;
        drop(self);
        Nowhere::at(address)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.log.is_over.store(true, Ordering::SeqCst);
        wake(self.address);
    }
}

/// A target with these addresses, and the user has agreed to everything. How long it waits is decided by the clock of the
/// user, which stands still until a test lets it go on.
pub(crate) fn target(routes: Vec<Route>, login: Option<Login>) -> WebDav {
    let target = WebDav::new(routes, login).unwrap();
    target.with_readable_password()
}
