//! The connection to a server, below every protocol, and the way from a call
//! that blocks to the asynchronous work.
//!
//! Everything that needs exact knowledge of the connection is here: whether
//! something was sent already, whether anything still moves, and what happens to
//! bytes that the system has accepted but not sent.

use std::{
    io,
    net::IpAddr,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    task::{Context, Poll, ready},
    time::Duration,
};

use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::{TcpSocket, TcpStream, lookup_host},
    runtime::{Builder, Handle, Runtime},
    task::JoinSet,
    time::{sleep, timeout},
};

use crate::target::{Control, Result, TargetError};

/// How often it is checked whether the user has cancelled and whether anything
/// has moved. A cancellation has to work within a second.
const TICK: Duration = Duration::from_millis(100);

/// The other addresses of a host are tried as well if one does not answer in
/// this time. The first connection wins.
const NEXT_ADDRESS_AFTER: Duration = Duration::from_millis(250);

/// So many addresses of a host are tried. More do not fit into the time.
const MAX_ADDRESSES: usize = 8;

/// So much is given to the system at once for sending.
///
/// What the system has accepted counts as progress, and nobody can see how much
/// of it is really on the way. Without a limit it can accept several megabytes.
/// They would take longer than the silence that is allowed on a slow connection,
/// and a good connection would be given up.
const SEND_BUFFER: u32 = 128 * 1024;

/// Stands for any number of bytes in [`Readings::room`].
const ANY: usize = usize::MAX;

/// What is known about a connection from outside.
///
/// A library can move the connection to a task of its own, so all of it can be
/// used from everywhere.
#[derive(Debug, Clone, Default)]
pub(crate) struct Meter(Arc<Readings>);

#[derive(Debug)]
struct Readings {
    /// Bytes that have moved in either direction, those of TLS included.
    moved: AtomicU64,
    /// Whether the first byte of a request was handed over for sending.
    has_begun: AtomicBool,
    /// Whether all of it was.
    is_handed_over: AtomicBool,
    /// Whether the connection has done what it was for.
    is_done: AtomicBool,
    /// How many bytes of the answer may still arrive.
    room: AtomicUsize,
}

impl Default for Readings {
    fn default() -> Self {
        Self {
            moved: AtomicU64::new(0),
            has_begun: AtomicBool::new(false),
            is_handed_over: AtomicBool::new(false),
            is_done: AtomicBool::new(false),
            room: AtomicUsize::new(ANY),
        }
    }
}

impl Meter {
    /// Whether a part of the request may have left this device.
    pub(crate) fn has_begun(&self) -> bool {
        self.0.has_begun.load(Ordering::SeqCst)
    }

    /// Notes whether a part of the request may have left this device. This comes
    /// before the attempt to send, not after it: an error does not tell whether
    /// something has left.
    pub(crate) fn set_begun(&self, has_begun: bool) {
        self.0.has_begun.store(has_begun, Ordering::SeqCst);
    }

    /// Whether the whole request was handed over for sending.
    pub(crate) fn is_handed_over(&self) -> bool {
        self.0.is_handed_over.load(Ordering::SeqCst)
    }

    /// Notes that the whole request was handed over for sending.
    pub(crate) fn set_handed_over(&self) {
        self.0.is_handed_over.store(true, Ordering::SeqCst);
    }

    /// Notes whether the connection may end in the usual way. If not, the system
    /// throws away what it has not sent yet: after a call has failed, a request
    /// must not arrive later on its own.
    pub(crate) fn set_done(&self, is_done: bool) {
        self.0.is_done.store(is_done, Ordering::SeqCst);
    }

    /// Limits the number of bytes that are read from now on, or ends the limit.
    pub(crate) fn set_room(&self, room: Option<usize>) {
        self.0.room.store(room.unwrap_or(ANY), Ordering::SeqCst);
    }

    /// Notes that bytes of an answer have arrived.
    ///
    /// # Errors
    ///
    /// [`io::ErrorKind::InvalidData`] if there is no room for them.
    pub(crate) fn take_room(&self, bytes: usize) -> io::Result<()> {
        let take = |room: usize| match room {
            ANY => Some(ANY),
            room => room.checked_sub(bytes),
        };
        let room = &self.0.room;
        room.try_update(Ordering::SeqCst, Ordering::SeqCst, take)
            .map(|_| ())
            .map_err(|_| io::ErrorKind::InvalidData.into())
    }

    fn count(&self, bytes: usize) {
        let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
        // It wraps around instead of ending the program.
        self.0.moved.fetch_add(bytes, Ordering::SeqCst);
    }

    fn moved(&self) -> u64 {
        self.0.moved.load(Ordering::SeqCst)
    }
}

/// Watches over work with a connection.
pub(crate) struct Watch<'a> {
    pub(crate) control: &'a dyn Control,
    pub(crate) meter: &'a Meter,
}

impl Watch<'_> {
    /// Goes on with the work until it is done.
    ///
    /// # Errors
    ///
    /// * the ones of the work,
    /// * [`TargetError::Cancelled`],
    /// * [`TargetError::NotReachable`] if nothing has moved for the time `limit`.
    pub(crate) async fn over<T>(
        &self,
        limit: Duration,
        work: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        let mut work = std::pin::pin!(work);
        let mut silence = Silence::new(self.meter.moved(), self.control.uptime());
        loop {
            if self.control.is_cancelled() {
                return Err(TargetError::Cancelled);
            }
            // The work comes first: what has arrived counts, even if the user
            // has cancelled in the meantime.
            if let Ok(result) = timeout(TICK, work.as_mut()).await {
                return result;
            }
            let silence = silence.notice(self.meter.moved(), self.control.uptime());
            if silence >= limit {
                return Err(TargetError::NotReachable);
            }
        }
    }
}

/// Measures how long nothing has moved.
///
/// The clock is the one that goes on while the device sleeps. After a long sleep
/// nobody is there any more at the other end, and to wait would only cost time.
struct Silence {
    moved: u64,
    since: Duration,
}

impl Silence {
    fn new(moved: u64, now: Duration) -> Self {
        Self { moved, since: now }
    }

    fn notice(&mut self, moved: u64, now: Duration) -> Duration {
        if moved != self.moved {
            *self = Self::new(moved, now);
        }
        now.saturating_sub(self.since)
    }
}

/// Connects to a host. It has to be within the time that a [`Watch`] gives.
///
/// `host` is the number of the host, or its name if that has to be looked up
/// first.
///
/// # Errors
///
/// [`TargetError::NotReachable`].
pub(crate) async fn dial(
    host: core::result::Result<IpAddr, &str>,
    port: u16,
    meter: &Meter,
) -> Result<Line> {
    let mut found = Vec::new();
    match host {
        Ok(number) => found.push((number, port).into()),
        Err(name) => {
            let addresses = lookup_host((name, port)).await;
            found.extend(addresses.map_err(|_| TargetError::NotReachable)?);
        }
    }
    let mut attempts = JoinSet::new();
    let mut delay = Duration::ZERO;
    for address in found.into_iter().take(MAX_ADDRESSES) {
        attempts.spawn(async move {
            sleep(delay).await;
            connect(address).await
        });
        delay = delay.saturating_add(NEXT_ADDRESS_AFTER);
    }
    while let Some(attempt) = attempts.join_next().await {
        if let Ok(Ok(stream)) = attempt {
            return Ok(Line {
                stream,
                meter: meter.clone(),
            });
        }
    }
    Err(TargetError::NotReachable)
}

async fn connect(address: std::net::SocketAddr) -> io::Result<TcpStream> {
    let socket = if address.is_ipv4() {
        TcpSocket::new_v4()?
    } else {
        TcpSocket::new_v6()?
    };
    socket.set_send_buffer_size(SEND_BUFFER)?;
    let stream = socket.connect(address).await?;
    // The end of a request must not wait for an answer to its beginning.
    stream.set_nodelay(true)?;
    Ok(stream)
}

/// A connection that counts what moves through it.
pub(crate) struct Line {
    stream: TcpStream,
    meter: Meter,
}

impl Line {
    /// What is known about this connection.
    pub(crate) fn meter(&self) -> &Meter {
        &self.meter
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        if !self.meter.0.is_done.load(Ordering::SeqCst) {
            // The system goes on sending for many minutes otherwise, also after
            // the network was gone for a while.
            let _ = self.stream.set_zero_linger();
        }
    }
}

impl AsyncRead for Line {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buffer.filled().len();
        let result = Pin::new(&mut self.stream).poll_read(cx, buffer);
        self.meter
            .count(buffer.filled().len().saturating_sub(before));
        result
    }
}

impl AsyncWrite for Line {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let written = ready!(Pin::new(&mut self.stream).poll_write(cx, bytes))?;
        self.meter.count(written);
        Poll::Ready(Ok(written))
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

/// Runs asynchronous work to its end. Nothing of it goes on afterwards, except
/// that the system may still be looking up a name.
///
/// # Errors
///
/// Those of the work and of [`Engine`].
pub(crate) fn block_on<T>(work: impl Future<Output = Result<T>>) -> Result<T> {
    Engine::new()?.run(work)
}

/// Runs asynchronous work in the thread that calls it. What the work has left
/// running stands still between two calls and ends with the engine.
pub(crate) struct Engine(Option<Runtime>);

impl Engine {
    /// # Errors
    ///
    /// * [`TargetError::Refused`] within asynchronous code: one runtime within
    ///   another would end the program,
    /// * [`TargetError::NotReachable`] if the system has nothing left for it.
    pub(crate) fn new() -> Result<Self> {
        demand_blocking()?;
        let runtime = Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build();
        let runtime = runtime.map_err(|_| TargetError::NotReachable)?;
        Ok(Self(Some(runtime)))
    }

    /// # Errors
    ///
    /// Those of the work, and [`TargetError::Refused`] as in [`Engine::new`].
    pub(crate) fn run<T>(&self, work: impl Future<Output = Result<T>>) -> Result<T> {
        demand_blocking()?;
        let runtime = self.0.as_ref().ok_or(TargetError::NotReachable)?;
        runtime.block_on(work)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            // Without this, the end would wait for the name of a host, and
            // within asynchronous code it would end the program.
            runtime.shutdown_background();
        }
    }
}

fn demand_blocking() -> Result<()> {
    if Handle::try_current().is_ok() {
        return Err(TargetError::Refused);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_is_measured_from_the_last_movement() {
        let seconds = Duration::from_secs;
        let mut silence = Silence::new(0, seconds(100));
        for (moved, now, expected) in [
            (0, 100, 0),
            (0, 129, 29),
            (0, 130, 30),
            (1, 131, 0),
            (1, 160, 29),
            // A byte every now and then is enough.
            (2, 161, 0),
            // The device has slept.
            (2, 7361, 7200),
            // The clock never goes back. If it does, nothing happens.
            (2, 50, 0),
        ] {
            assert_eq!(silence.notice(moved, seconds(now)), seconds(expected));
        }
    }

    #[test]
    fn only_so_much_may_arrive_as_there_is_room() {
        let meter = Meter::default();
        meter.take_room(usize::MAX).unwrap();
        meter.set_room(Some(10));
        meter.take_room(4).unwrap();
        meter.take_room(6).unwrap();
        meter.take_room(0).unwrap();
        let error = meter.take_room(1).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        meter.set_room(None);
        meter.take_room(1).unwrap();
    }

    #[test]
    fn the_usual_patience() {
        let patience = crate::setup::Patience::default();
        assert_eq!(patience.connect, Duration::from_secs(25));
        assert_eq!(patience.silence, Duration::from_secs(60));
        // The last address of a host still has some time left.
        let last = NEXT_ADDRESS_AFTER * u32::try_from(MAX_ADDRESSES).unwrap();
        assert!(last < crate::ways::FIRST_TRY);
    }

    /// One runtime within another would end the program, and so would the end of
    /// one within another.
    #[test]
    fn within_asynchronous_code_nothing_breaks() {
        let engine = Engine::new().unwrap();
        assert_eq!(engine.run(async { Ok(1) }), Ok(1));
        let outer = Builder::new_current_thread().build().unwrap();
        outer.block_on(async move {
            assert_eq!(engine.run(async { Ok(1) }), Err(TargetError::Refused));
            assert_eq!(block_on(async { Ok(1) }), Err(TargetError::Refused));
            drop(engine);
        });
    }

    /// What is left running holds a connection. It has to end with the engine and
    /// not some time later.
    #[test]
    fn nothing_outlives_the_engine() {
        struct Held(Arc<AtomicBool>);
        impl Drop for Held {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let is_over = Arc::new(AtomicBool::new(false));
        let held = Held(Arc::clone(&is_over));
        let engine = Engine::new().unwrap();
        let start = async {
            tokio::spawn(async move {
                let _held = held;
                std::future::pending::<()>().await;
            });
            Ok(())
        };
        engine.run(start).unwrap();
        engine.run(async { Ok(()) }).unwrap();
        assert!(!is_over.load(Ordering::SeqCst));
        drop(engine);
        assert!(is_over.load(Ordering::SeqCst));
    }
}
