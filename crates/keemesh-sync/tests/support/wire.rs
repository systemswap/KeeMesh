//! Somebody between a device and a server who passes on every byte, except where a
//! test wants something else. He knows nothing of what the bytes mean, so he is the
//! same for every protocol, encrypted or not.

use std::{
    io::Read,
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use super::{
    reading::{has_more, send},
    waking::wake,
};

/// Which way the bytes go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direction {
    ToServer,
    ToDevice,
}

/// How much of a piece still goes through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    Nothing,
    Half,
    All,
}

/// A place in everything that goes through the wire. A piece is what one side sends
/// at once: a request, an answer, or a part of a large one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Place {
    pub(crate) direction: Direction,
    /// The number of the piece in this direction, from 0.
    pub(crate) piece: usize,
    pub(crate) part: Part,
}

/// What happens at a place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Break {
    /// The connection ends.
    Ends,
    /// The same, and no other one comes about until the end of the sync.
    Gone,
    /// The device is in another network now. Nothing goes through this connection any
    /// more, and nobody says so. New ones work.
    Moved,
    /// The network is still there, but nothing goes through any more, whatever the
    /// device tries.
    Dead,
    /// Nothing comes back any more. What the device has sent and still sends arrives
    /// much later, when it has long given up.
    Late,
    /// Somebody else syncs at this moment, and then it goes on.
    Meanwhile,
    /// The server starts again and knows nobody any more.
    Restarts,
    /// The server ends all sessions and keeps the connections.
    Expires,
    /// Somebody has changed the password. Who is in stays in.
    Locked,
}

impl Break {
    pub(crate) const ALL: [Self; 9] = [
        Self::Ends,
        Self::Gone,
        Self::Moved,
        Self::Dead,
        Self::Late,
        Self::Meanwhile,
        Self::Restarts,
        Self::Expires,
        Self::Locked,
    ];

    /// Whether something that was on its way can be lost.
    pub(crate) fn loses_something(self) -> bool {
        !matches!(self, Self::Meanwhile | Self::Expires | Self::Locked)
    }
}

/// What becomes of new connections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Network {
    Works,
    Ends,
    IsSilent,
}

/// What becomes of the rest that comes through a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rest {
    Passes,
    IsLost,
    IsKept,
}

struct Line {
    /// The port from which it comes to the server.
    port: u16,
    /// Somebody has cut it.
    is_cut: AtomicBool,
    /// It was of no use any more when this sync began.
    is_former: AtomicBool,
    rest: Mutex<Rest>,
    device: TcpStream,
    server: TcpStream,
    /// What the server gets later.
    kept: Mutex<Vec<u8>>,
    /// The server says nothing more.
    has_ended: AtomicBool,
    /// The device has sent something into the void and has not closed its end, so it
    /// waits for an answer that does not come.
    is_asked_in_vain: AtomicBool,
}

struct State {
    /// The number of the sync. What happens at the very end of one can come here
    /// when the next one has begun, and must not disturb that.
    sync: u64,
    plan: Option<(Place, Break)>,
    /// How many pieces have come in each direction.
    pieces: [usize; 2],
    /// The place was reached, and the play has to do something.
    event: Option<Break>,
    network: Network,
    /// Whether the device waits for something that does not come.
    is_silent: bool,
    is_over: bool,
    lines: Vec<Arc<Line>>,
    pumps: Vec<JoinHandle<()>>,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    server: SocketAddr,
    /// Is called with every piece.
    witness: Box<dyn Fn() + Send + Sync>,
}

pub(crate) struct Wire {
    shared: Arc<Shared>,
    address: SocketAddr,
    is_over: Arc<AtomicBool>,
    listener: Option<JoinHandle<()>>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// The place is reached. Waits until the play has done its part.
    fn reach(&self, event: Break) {
        let mut state = self.lock();
        state.event = Some(event);
        self.changed.notify_all();
        let is_waiting = |state: &mut State| state.event.is_some() && !state.is_over;
        drop(self.changed.wait_while(state, is_waiting).unwrap());
    }

    /// Changes something for the rest of this sync, unless it is over.
    fn until_the_end_of(&self, sync: u64, change: impl FnOnce(&mut State)) {
        let mut state = self.lock();
        if state.sync == sync {
            change(&mut state);
        }
    }
}

impl Line {
    fn is_broken(&self) -> bool {
        self.is_cut.load(Ordering::SeqCst) || *self.rest.lock().unwrap() != Rest::Passes
    }

    fn end(&self) {
        self.is_cut.store(true, Ordering::SeqCst);
        let _ = self.device.shutdown(Shutdown::Both);
        let _ = self.server.shutdown(Shutdown::Both);
    }

    /// Nothing more comes from the device. Waits until the server has understood.
    fn finish(&self) {
        let _ = self.server.shutdown(Shutdown::Write);
        // The other pump reads the answers. It is over when the server is.
        while !self.has_ended.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(1));
        }
    }
}

impl Wire {
    pub(crate) fn new(server: SocketAddr, witness: impl Fn() + Send + Sync + 'static) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                sync: 0,
                plan: None,
                pieces: [0; 2],
                event: None,
                network: Network::Works,
                is_silent: false,
                is_over: false,
                lines: Vec::new(),
                pumps: Vec::new(),
            }),
            changed: Condvar::new(),
            server,
            witness: Box::new(witness),
        });
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let is_over = Arc::new(AtomicBool::new(false));
        let thread = {
            let (shared, is_over) = (Arc::clone(&shared), Arc::clone(&is_over));
            thread::spawn(move || {
                for device in listener.incoming() {
                    if is_over.load(Ordering::SeqCst) {
                        break;
                    }
                    connect(&shared, device.unwrap());
                }
            })
        };
        Self {
            shared,
            address,
            is_over,
            listener: Some(thread),
        }
    }

    /// Where the device finds the server.
    pub(crate) fn address(&self) -> SocketAddr {
        self.address
    }

    /// Everything works again, except what happens at the place in the plan.
    pub(crate) fn begin(&self, plan: Option<(Place, Break)>) {
        let mut state = self.shared.lock();
        state.sync += 1;
        state.plan = plan;
        state.pieces = [0; 2];
        state.network = Network::Works;
        state.is_silent = false;
        // Nobody has waited any more for what happened at the end of the last sync.
        state.event = None;
        for line in state.lines.iter().filter(|line| line.is_broken()) {
            line.is_former.store(true, Ordering::SeqCst);
        }
        self.shared.changed.notify_all();
    }

    /// Whether what has come to the server from this port belongs to this sync. A
    /// request of an earlier one can still be under way, but nobody waits for the
    /// answer any more.
    pub(crate) fn has(&self, port: u16) -> bool {
        let state = self.shared.lock();
        let is_former = |line: &Line| line.is_former.load(Ordering::SeqCst);
        let mut lines = state.lines.iter();
        lines.any(|line| line.port == port && !is_former(line))
    }

    /// How many pieces have gone through since then.
    pub(crate) fn pieces(&self) -> [usize; 2] {
        self.shared.lock().pieces
    }

    /// Whether the place in the plan was not reached.
    pub(crate) fn is_planned(&self) -> bool {
        self.shared.lock().plan.is_some()
    }

    /// Waits for a moment until the place is reached.
    pub(crate) fn wait_for_event(&self) -> Option<Break> {
        let state = self.shared.lock();
        let is_waiting = |state: &mut State| state.event.is_none() && !state.is_over;
        let moment = Duration::from_millis(1);
        let wait = self
            .shared
            .changed
            .wait_timeout_while(state, moment, is_waiting);
        wait.unwrap().0.event
    }

    /// The play has done its part.
    pub(crate) fn go_on(&self) {
        self.shared.lock().event = None;
        self.shared.changed.notify_all();
    }

    pub(crate) fn is_silent(&self) -> bool {
        let state = self.shared.lock();
        let is_asked_in_vain = |line: &Arc<Line>| line.is_asked_in_vain.load(Ordering::SeqCst);
        state.is_silent || state.lines.iter().any(is_asked_in_vain)
    }

    /// Ends all connections.
    pub(crate) fn end_all(&self) {
        let state = self.shared.lock();
        state.lines.iter().for_each(|line| line.end());
    }

    /// Brings to the server what was kept, and waits until it has done all of it.
    pub(crate) fn deliver(&self) {
        let lines = self.shared.lock().lines.clone();
        for line in lines {
            let rest = std::mem::replace(&mut *line.rest.lock().unwrap(), Rest::IsLost);
            if rest != Rest::IsKept {
                *line.rest.lock().unwrap() = rest;
                continue;
            }
            let kept = std::mem::take(&mut *line.kept.lock().unwrap());
            let _ = send(&line.server, &kept);
            line.finish();
        }
    }

    /// The server notices that the device is gone, and does what it does then.
    pub(crate) fn finish(&self) {
        let lines = self.shared.lock().lines.clone();
        for line in lines {
            *line.rest.lock().unwrap() = Rest::IsLost;
            line.finish();
        }
    }
}

impl Drop for Wire {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::SeqCst);
        wake(self.address);
        let listener = self.listener.take().unwrap().join();
        self.shared.lock().is_over = true;
        self.shared.changed.notify_all();
        self.end_all();
        let pumps = std::mem::take(&mut self.shared.lock().pumps);
        let pumps: Vec<_> = pumps.into_iter().map(JoinHandle::join).collect();
        if !thread::panicking() {
            listener.unwrap();
            pumps.into_iter().for_each(|pump| pump.unwrap());
        }
    }
}

fn connect(shared: &Arc<Shared>, device: TcpStream) {
    let network = shared.lock().network;
    if network == Network::Ends {
        return;
    }
    let server = TcpStream::connect(shared.server).unwrap();
    for stream in [&device, &server] {
        stream.set_nodelay(true).unwrap();
    }
    let line = Arc::new(Line {
        port: server.local_addr().unwrap().port(),
        is_cut: AtomicBool::new(false),
        is_former: AtomicBool::new(false),
        rest: Mutex::new(match network {
            Network::IsSilent => Rest::IsLost,
            _ => Rest::Passes,
        }),
        device,
        server,
        kept: Mutex::default(),
        has_ended: AtomicBool::new(false),
        is_asked_in_vain: AtomicBool::new(false),
    });
    // Before anything goes through: whoever asks for the line of an answer finds it.
    shared.lock().lines.push(Arc::clone(&line));
    let pumps = [Direction::ToServer, Direction::ToDevice].map(|direction| {
        let (shared, line) = (Arc::clone(shared), Arc::clone(&line));
        thread::spawn(move || pump(&shared, &line, direction))
    });
    shared.lock().pumps.extend(pumps);
}

/// Passes on what comes from one side until it is over.
fn pump(shared: &Shared, line: &Line, direction: Direction) {
    let (mut from, to) = match direction {
        Direction::ToServer => (&line.device, &line.server),
        Direction::ToDevice => (&line.server, &line.device),
    };
    let mut buffer = vec![0; 1 << 16];
    while has_more(from, || line.is_cut.load(Ordering::SeqCst))
        && let Ok(count @ 1..) = from.read(&mut buffer)
    {
        let bytes = &buffer[..count];
        let rest = *line.rest.lock().unwrap();
        if rest != Rest::Passes {
            if rest == Rest::IsKept && direction == Direction::ToServer {
                line.kept.lock().unwrap().extend_from_slice(bytes);
            }
            // Somebody may still use this connection in the next sync. But what comes late
            // from an earlier sync does not tell that anybody waits for an answer, and the
            // clock must not run faster for it.
            if direction == Direction::ToServer {
                line.is_asked_in_vain.store(true, Ordering::SeqCst);
            }
            continue;
        }
        (shared.witness)();
        let Some((sync, part, event)) = arrive(shared, direction) else {
            if send(to, bytes).is_err() {
                break;
            }
            continue;
        };
        let (now, later) = bytes.split_at(match part {
            Part::Nothing => 0,
            Part::Half => count / 2,
            Part::All => count,
        });
        let _ = send(to, now);
        shared.reach(event);
        match event {
            Break::Meanwhile | Break::Expires | Break::Locked => {
                let _ = send(to, later);
                continue;
            }
            Break::Ends | Break::Gone | Break::Restarts => {
                if event == Break::Gone {
                    shared.until_the_end_of(sync, |state| state.network = Network::Ends);
                }
                line.end();
                break;
            }
            Break::Moved | Break::Dead => {
                *line.rest.lock().unwrap() = Rest::IsLost;
            }
            Break::Late => {
                if direction == Direction::ToServer {
                    line.kept.lock().unwrap().extend_from_slice(later);
                }
                *line.rest.lock().unwrap() = Rest::IsKept;
            }
        }
        shared.until_the_end_of(sync, |state| {
            state.is_silent = true;
            if event == Break::Dead {
                state.network = Network::IsSilent;
            }
        });
    }
    match direction {
        Direction::ToDevice => line.has_ended.store(true, Ordering::SeqCst),
        Direction::ToServer => line.is_asked_in_vain.store(false, Ordering::SeqCst),
    }
    // Otherwise the other side does not notice that this one is gone.
    if *line.rest.lock().unwrap() == Rest::Passes {
        let _ = to.shutdown(Shutdown::Write);
    }
}

/// Counts a piece. Returns what happens in which sync if it is the one in the plan.
fn arrive(shared: &Shared, direction: Direction) -> Option<(u64, Part, Break)> {
    let mut state = shared.lock();
    let pieces = &mut state.pieces[usize::from(direction == Direction::ToDevice)];
    let number = *pieces;
    *pieces += 1;
    let (place, event) = state.plan?;
    if place.direction != direction || place.piece != number {
        return None;
    }
    state.plan = None;
    Some((state.sync, place.part, event))
}
