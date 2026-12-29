//! A small server in the same process that does what a test wants, right or wrong.

use std::{
    collections::BTreeMap,
    io::Read,
    net::{Shutdown, TcpListener, TcpStream},
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use keemesh_sync::smb::{Address, Login, Smb};
use smb2::types::{Command, Dialect};

use super::{
    connection::Connection,
    disk::Disk,
    shares::Shares,
    support::reading::{has_more, send},
};

pub(crate) const SHARE: &str = "My Share";
pub(crate) const FOLDER: &str = "Fächer & Co";
pub(crate) const NAME: &str = "Familie Übung.kdbx";
pub(crate) const USER: &str = "Jürgen";
pub(crate) const PASSWORD: &str = "pass wörd €";

/// How the server is set up.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Settings {
    pub(crate) dialect: Dialect,
    pub(crate) encrypts: bool,
    /// Whether requests can have more than 64 KiB.
    pub(crate) is_large: bool,
    /// The most credits that the server gives with one answer.
    pub(crate) credits: u16,
    pub(crate) tells_time: bool,
    /// What the server says to every login.
    pub(crate) refuses_with: Option<u32>,
    /// Lets everybody in whose login is wrong, as a guest.
    pub(crate) lets_guests_in: bool,
    /// Whether the end of a connection goes unnoticed, as after the loss of a
    /// network.
    pub(crate) is_slow_to_notice: bool,
    /// Whether somebody in between has changed what was agreed on.
    pub(crate) is_weakened: bool,
    /// The most that a list has at once.
    pub(crate) transact: u32,
    /// After so many bytes from the client the server ends the connection.
    pub(crate) hears: Option<usize>,
    /// After so many bytes to the client the server ends the connection.
    pub(crate) says: Option<usize>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            dialect: Dialect::Smb3_1_1,
            encrypts: true,
            is_large: true,
            credits: 512,
            tells_time: true,
            refuses_with: None,
            lets_guests_in: false,
            is_slow_to_notice: false,
            is_weakened: false,
            transact: 1024 * 1024,
            hears: None,
            says: None,
        }
    }
}

/// An answer before it is signed or encrypted.
pub(crate) struct Answer {
    pub(crate) status: u32,
    pub(crate) command: Command,
    pub(crate) body: Vec<u8>,
}

type Change<T> = Box<dyn FnOnce(&mut T) + Send>;

/// What the server does with a request.
pub(crate) enum Act {
    Do,
    /// Changes something first, and does it then.
    DoWith(fn(&mut State)),
    /// Refuses it with this status and does nothing.
    Refuse(u32),
    /// Ends the connection and does nothing.
    Leave,
    /// Does it, and ends the connection without an answer.
    DoAndLeave,
    /// Does nothing and says nothing.
    Ignore,
    /// Does it when [`Server::deliver`] is called, and says nothing.
    Later,
    /// Says first that it takes a while.
    DoSlowly,
    /// Does it, and calls this again and again while it sends the answer.
    DoInParts(Box<dyn FnMut() + Send>),
    /// Does it and says something else. The server itself is wrong here.
    Alter(Change<Answer>),
    /// Does it, somebody on the way damages the answer, and the connection ends.
    Damage(Change<Vec<u8>>),
    /// Does it, sends these bytes instead of an answer, and ends the connection.
    SayAndLeave(Vec<u8>),
    /// The same, but the connection goes on.
    Say(Vec<u8>),
    /// Does it, and answers without a signature or encryption.
    DoOpenly,
}

/// Decides what happens with a request. The number counts the requests of this
/// kind, from 0.
pub(crate) type Script = Box<dyn FnMut(Command, usize) -> Act + Send>;

/// A request that has arrived.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Seen {
    pub(crate) command: Command,
    /// How many bytes had come from the client before it.
    pub(crate) start: usize,
    /// How many bytes had gone to the client before the answer.
    pub(crate) said: usize,
}

/// Somebody has tried to sign in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Visit {
    pub(crate) user: String,
    pub(crate) domain: String,
    /// The session that is to be ended first.
    pub(crate) previous: u64,
    pub(crate) is_let_in: bool,
}

/// A request that is still under way.
pub(crate) struct Late {
    pub(crate) session: u64,
    pub(crate) command: Command,
    pub(crate) body: Vec<u8>,
}

pub(crate) struct State {
    pub(crate) settings: Settings,
    pub(crate) disk: Disk,
    pub(crate) shares: Shares,
    pub(crate) script: Script,
    pub(crate) seen: Vec<Seen>,
    pub(crate) visits: Vec<Visit>,
    /// The ports of the clients that were not let in.
    pub(crate) refused: Vec<u16>,
    pub(crate) connections: usize,
    /// The numbers of the sessions that have not ended.
    pub(crate) sessions: Vec<u64>,
    pub(crate) last_session: u64,
    pub(crate) late: Vec<Late>,
    /// Whether every message of the client is kept.
    pub(crate) keeps_all: bool,
    /// The messages of the client as they have arrived.
    pub(crate) heard: Vec<u8>,
    /// What the client has done wrong.
    pub(crate) faults: Vec<String>,
    counts: BTreeMap<u16, usize>,
}

impl State {
    /// What is to be done with the next request of this kind.
    pub(crate) fn act(&mut self, command: Command) -> Act {
        let count = self.counts.entry(command.into()).or_default();
        *count += 1;
        (self.script)(command, *count - 1)
    }

    pub(crate) fn end_session(&mut self, session: u64) {
        self.sessions.retain(|it| *it != session);
        self.disk.end_session(session);
    }

    /// The kinds of all requests.
    pub(crate) fn commands(&self) -> Vec<Command> {
        self.seen.iter().map(|seen| seen.command).collect()
    }
}

/// What the threads of a server share.
#[derive(Clone)]
pub(crate) struct Shared(Arc<(Mutex<State>, Condvar)>);

impl Shared {
    pub(crate) fn lock(&self) -> MutexGuard<'_, State> {
        self.0.0.lock().unwrap()
    }

    /// Something has happened that somebody can wait for.
    pub(crate) fn tell(&self) {
        self.0.1.notify_all();
    }

    fn wait_until(&self, mut is_so: impl FnMut(&State) -> bool) {
        let state = self.lock();
        drop(self.0.1.wait_while(state, |state| !is_so(state)).unwrap());
    }
}

pub(crate) struct Server {
    shared: Shared,
    port: u16,
    is_over: Arc<AtomicBool>,
    listener: Option<JoinHandle<()>>,
}

impl Server {
    /// A server with an empty folder.
    pub(crate) fn new(settings: Settings) -> Self {
        Self::with(settings, |_| {})
    }

    pub(crate) fn with(settings: Settings, prepare: impl FnOnce(&mut Disk)) -> Self {
        let mut disk = Disk::new();
        disk.folders.push(FOLDER.to_owned());
        prepare(&mut disk);
        let state = State {
            settings,
            disk,
            shares: Shares::new(),
            script: Box::new(|_, _| Act::Do),
            seen: Vec::new(),
            visits: Vec::new(),
            refused: Vec::new(),
            connections: 0,
            sessions: Vec::new(),
            last_session: 0x0001_0000_0000,
            late: Vec::new(),
            keeps_all: false,
            heard: Vec::new(),
            faults: Vec::new(),
            counts: BTreeMap::new(),
        };
        let shared = Shared(Arc::new((Mutex::new(state), Condvar::new())));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let is_over = Arc::new(AtomicBool::new(false));
        let listener = {
            let (shared, is_over) = (shared.clone(), Arc::clone(&is_over));
            thread::spawn(move || listen(&listener, &shared, &is_over))
        };
        Self {
            shared,
            port,
            is_over,
            listener: Some(listener),
        }
    }

    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        self.shared.lock()
    }

    pub(crate) fn script(&self, script: impl FnMut(Command, usize) -> Act + Send + 'static) {
        let mut state = self.state();
        state.counts.clear();
        state.script = Box::new(script);
    }

    /// Does `act` with the request of this kind that comes next, and after that
    /// what is right.
    pub(crate) fn once(&self, command: Command, act: impl FnOnce() -> Act + Send + 'static) {
        self.nth(command, 0, act);
    }

    /// Does `act` with one of the next requests of this kind.
    pub(crate) fn nth(
        &self,
        command: Command,
        number: usize,
        act: impl FnOnce() -> Act + Send + 'static,
    ) {
        let mut act = Some(act);
        self.script(move |other, count| {
            if other == command && count == number {
                act.take().unwrap()()
            } else {
                Act::Do
            }
        });
    }

    pub(crate) fn host(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    pub(crate) fn address(&self) -> Address {
        Address::of_file(&self.host(), SHARE, &format!("{FOLDER}\\{NAME}")).unwrap()
    }

    pub(crate) fn target(&self) -> Smb {
        Smb::new(vec![self.address()], login()).unwrap()
    }

    /// How many requests of this kind have arrived.
    pub(crate) fn count(&self, command: Command) -> usize {
        let state = self.state();
        state.commands().iter().filter(|it| **it == command).count()
    }

    /// Makes a call that waits in vain for the answer to a request of this kind,
    /// and does `then` as long as it waits.
    pub(crate) fn during<R: Send>(
        &self,
        command: Command,
        call: impl FnOnce() -> R + Send,
        mut then: impl FnMut(),
    ) -> R {
        let count = self.count(command);
        thread::scope(|scope| {
            let call = scope.spawn(call);
            self.wait_for(command, count + 1);
            while !call.is_finished() {
                then();
                thread::sleep(Duration::from_millis(1));
            }
            call.join().unwrap()
        })
    }

    /// Waits until so many requests of this kind have arrived.
    pub(crate) fn wait_for(&self, command: Command, count: usize) {
        self.shared.wait_until(|state| {
            let seen = state.seen.iter().filter(|seen| seen.command == command);
            seen.count() >= count
        });
    }

    /// Waits until every connection has ended that is no longer used.
    pub(crate) fn wait_for_end(&self, sessions: usize) {
        self.shared
            .wait_until(|state| state.sessions.len() <= sessions);
    }

    /// Carries out what is still under way, as far as its session has not ended.
    /// Returns how many requests were carried out.
    pub(crate) fn deliver(&self) -> usize {
        let mut state = self.state();
        let late = std::mem::take(&mut state.late);
        let mut count = 0;
        for late in late {
            if state.sessions.contains(&late.session) {
                let session = late.session;
                super::requests::carry_out(&mut state, late.command, &late.body, session);
                count += 1;
            }
        }
        count
    }
}

pub(crate) fn login() -> Login {
    Login::new(USER, PASSWORD.to_owned().into()).unwrap()
}

/// The path of a file beside the database.
pub(crate) fn path(name: &str) -> String {
    format!("{FOLDER}\\{name}")
}

impl Drop for Server {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::SeqCst);
        // Wakes the thread that waits for connections.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        let result = self.listener.take().unwrap().join();
        if !thread::panicking() {
            result.unwrap();
            assert_eq!(self.state().faults, [""; 0]);
        }
    }
}

fn listen(listener: &TcpListener, shared: &Shared, is_over: &Arc<AtomicBool>) {
    let mut open: Vec<(TcpStream, JoinHandle<()>)> = Vec::new();
    loop {
        let accepted = listener.accept();
        if is_over.load(Ordering::SeqCst) {
            break;
        }
        // Windows counts it as an error if the client has gone by now. The next one is
        // served all the same.
        let Ok((stream, client)) = accepted else {
            continue;
        };
        stream.set_nodelay(true).unwrap();
        let settings = {
            let mut state = shared.lock();
            state.connections += 1;
            state.settings
        };
        let line = Line {
            stream: stream.try_clone().unwrap(),
            port: client.port(),
            heard: 0,
            said: 0,
            hears: settings.hears,
            says: settings.says,
            is_strange: false,
            between: None,
            is_over: Arc::clone(is_over),
        };
        let connection = Connection::new(line, shared.clone());
        open.push((stream, thread::spawn(move || connection.serve())));
    }
    for (stream, thread) in open {
        let _ = stream.shutdown(Shutdown::Both);
        thread.join().unwrap();
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        // The thread that waits for connections has the stream as well.
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

/// A connection that ends after a number of bytes in either direction.
pub(crate) struct Line {
    stream: TcpStream,
    /// The one of the client.
    pub(crate) port: u16,
    pub(crate) heard: usize,
    pub(crate) said: usize,
    hears: Option<usize>,
    says: Option<usize>,
    /// Whether somebody else is at the other end.
    pub(crate) is_strange: bool,
    /// If it is there, the next message is sent in ten parts, with this between
    /// them.
    pub(crate) between: Option<Box<dyn FnMut() + Send>>,
    /// Whether the server ends.
    is_over: Arc<AtomicBool>,
}

impl Line {
    /// The next message, or `None` if there is no more.
    pub(crate) fn hear(&mut self) -> Option<Vec<u8>> {
        let mut length = [0; 4];
        self.fill(&mut length)?;
        if self.heard == length.len() && length[0] != 0 {
            // Another program on this computer has looked for a server of its own
            // that had this port before.
            self.is_strange = true;
            return None;
        }
        assert_eq!(length[0], 0, "the kind of a message");
        let length = usize::try_from(u32::from_be_bytes(length)).unwrap();
        let mut message = vec![0; length];
        self.fill(&mut message)?;
        Some(message)
    }

    fn fill(&mut self, buffer: &mut [u8]) -> Option<()> {
        let room = self.hears.map_or(usize::MAX, |hears| hears - self.heard);
        let part = buffer.len().min(room);
        let mut rest = &mut buffer[..part];
        while !rest.is_empty() {
            let is_over = || self.is_over.load(Ordering::SeqCst);
            if !has_more(&self.stream, is_over) {
                return None;
            }
            let count = self.stream.read(rest).ok().filter(|count| *count > 0)?;
            rest = &mut rest[count..];
        }
        self.heard += part;
        // At the limit it is over, even if this message is complete.
        (part < room).then_some(())
    }

    pub(crate) fn say(&mut self, message: &[u8]) -> Option<()> {
        let length = u32::try_from(message.len()).unwrap().to_be_bytes();
        self.say_as_it_is(&[&length, message].concat())
    }

    pub(crate) fn say_as_it_is(&mut self, bytes: &[u8]) -> Option<()> {
        let room = self.says.map_or(usize::MAX, |says| says - self.said);
        let part = bytes.len().min(room);
        let mut between = self.between.take();
        let size = if between.is_some() { 10 } else { 1 };
        for part in bytes[..part].chunks(part.div_ceil(size).max(1)) {
            send(&self.stream, part).ok()?;
            if let Some(between) = &mut between {
                between();
            }
        }
        self.said += part;
        (part < room).then_some(())
    }
}
