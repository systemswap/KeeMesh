//! One request and its answer.
//!
//! Every request has a connection of its own. A connection that has waited for
//! the next request can have been closed by the server in the meantime. Then
//! nobody knows whether a request still got through, and libraries like to repeat
//! it. Here nothing is ever repeated.

use std::{
    convert::Infallible,
    error::Error,
    future::poll_fn,
    io,
    pin::{Pin, pin},
    task::{Context, Poll},
    time::Duration,
};

use hyper::{
    HeaderMap, Method, StatusCode, Uri,
    body::{Body, Bytes, Frame, Incoming, SizeHint},
    client::conn::http1::{Builder, Connection, SendRequest},
    header::{CONTENT_ENCODING, DATE, HeaderName, RETRY_AFTER, TRANSFER_ENCODING},
};

use super::{date, pipe::Pipe};
use crate::{
    connection::Meter,
    target::{Result, TargetError},
    tls,
};

/// Largest head of an answer, with everything that comes before it. A server can
/// send any number of preliminary answers.
const MAX_HEAD: usize = 256 * 1024;

/// The longest time for which a server can send us away. A mistake there must not
/// end the sync for days.
const LONGEST_WAIT: Duration = Duration::from_secs(60 * 60);

/// So much of the content is handed over for sending at once.
const PIECE: usize = 64 * 1024;

/// A request.
#[derive(Debug, Clone)]
pub(super) struct Request {
    pub(super) method: Method,
    /// The path, encoded.
    pub(super) path: String,
    pub(super) headers: HeaderMap,
    pub(super) content: Bytes,
    /// So much of the content is sent, and then nothing more, although the server
    /// was told its whole size. `None` for all of it.
    pub(super) stops_after: Option<usize>,
}

/// An answer whose content has not been read yet.
pub(super) struct Answer {
    pub(super) status: StatusCode,
    pub(super) headers: HeaderMap,
    content: Incoming,
    connection: Option<Connection<Pipe, Content>>,
    /// The connection could end without it.
    _sender: SendRequest<Content>,
    meter: Meter,
}

impl Answer {
    /// Sends a request and waits for the head of the answer.
    ///
    /// # Errors
    ///
    /// * [`TargetError::NotReachable`] if the connection ends before,
    /// * [`TargetError::Refused`] if the answer makes no sense, or if the request
    ///   cannot be written.
    ///
    /// Whether the request may have been sent is up to
    /// [`Meter::has_begun`].
    pub(super) async fn to(request: Request, pipe: Pipe, meter: &Meter) -> Result<Self> {
        let content = Content::new(request.content, request.stops_after, meter);
        let mut message = hyper::Request::new(content);
        *message.method_mut() = request.method;
        *message.uri_mut() = Uri::try_from(request.path).map_err(|_| TargetError::Refused)?;
        *message.headers_mut() = request.headers;

        meter.set_room(Some(MAX_HEAD));
        let handshake = Builder::new().max_buf_size(MAX_HEAD).handshake(pipe).await;
        let (mut sender, connection) = handshake.map_err(|error| failure(&error))?;
        let mut connection = Some(connection);
        let answer = drive(&mut connection, sender.send_request(message)).await;
        let (head, content) = answer.map_err(|error| failure(&error))?.into_parts();
        meter.set_room(None);
        Ok(Self {
            status: head.status,
            headers: head.headers,
            content,
            connection,
            _sender: sender,
            meter: meter.clone(),
        })
    }

    /// The connection that the answer comes through.
    pub(super) fn meter(&self) -> &Meter {
        &self.meter
    }

    /// The value of a header, if it is there once and is text.
    /// What an answer means that asks to come back later (NET-18): how long to wait,
    /// if the server says so, in seconds or as a date (RFC 9110, section 10.2.3).
    pub(super) fn busy(&self) -> TargetError {
        let text = self.header(RETRY_AFTER).unwrap_or_default().trim();
        let seconds = text.parse().ok().or_else(|| {
            // By the clock of the server, which can be another one than ours.
            let now = date::parse(self.header(DATE)?)?;
            let until = date::parse(text)?;
            u64::try_from(until.seconds().checked_sub(now.seconds())?).ok()
        });
        TargetError::Busy(Duration::from_secs(seconds.unwrap_or(0)).min(LONGEST_WAIT))
    }

    pub(super) fn header(&self, name: HeaderName) -> Option<&str> {
        let mut values = self.headers.get_all(name).iter();
        match (values.next(), values.next()) {
            (Some(value), None) => value.to_str().ok(),
            _ => None,
        }
    }

    /// Ends the connection without reading the content.
    pub(super) fn leave(self) {
        self.meter.set_done(true);
    }

    /// Reads the content.
    ///
    /// # Errors
    ///
    /// * [`TargetError::TooLarge`] as soon as it is clear that it has more than
    ///   `limit` bytes, or if there is no memory for it,
    /// * [`TargetError::NotReachable`] if the connection ends too early,
    /// * [`TargetError::Refused`] if the content is compressed although that was
    ///   not asked for, or if it cannot be told from the beginning of a longer
    ///   one.
    pub(super) async fn read(mut self, limit: u64) -> Result<Vec<u8>> {
        if !self.is_as_it_is() {
            return Err(TargetError::Refused);
        }
        let mut read = Vec::new();
        match self.content.size_hint().exact() {
            Some(length) if length > limit => return Err(TargetError::TooLarge),
            Some(length) => reserve(&mut read, length)?,
            None if self.headers.contains_key(TRANSFER_ENCODING) => {}
            // It ends where the connection ends, and nobody knows why it does.
            None => return Err(TargetError::Refused),
        }
        loop {
            let content = &mut self.content;
            let next = poll_fn(|cx| Pin::new(&mut *content).poll_frame(cx));
            let Some(frame) = drive(&mut self.connection, next).await else {
                self.meter.set_done(true);
                return Ok(read);
            };
            let frame = frame.map_err(|error| failure(&error))?;
            // Everything else is a header that comes after the content.
            let Ok(data) = frame.into_data() else {
                continue;
            };
            let length = u64::try_from(read.len().saturating_add(data.len()));
            if length.map_or(true, |length| length > limit) {
                return Err(TargetError::TooLarge);
            }
            read.try_reserve(data.len())
                .map_err(|_| TargetError::TooLarge)?;
            read.extend_from_slice(&data);
        }
    }

    /// Whether the content arrives as it is at the server. Some servers and boxes
    /// between compress it although nobody has asked for that.
    fn is_as_it_is(&self) -> bool {
        let is_only = |name: HeaderName, allowed: &str| {
            let mut values = self.headers.get_all(name).iter();
            values.all(|value| value.as_bytes().eq_ignore_ascii_case(allowed.as_bytes()))
        };
        is_only(CONTENT_ENCODING, "identity") && is_only(TRANSFER_ENCODING, "chunked")
    }
}

fn reserve(place: &mut Vec<u8>, length: u64) -> Result<()> {
    let length = usize::try_from(length).map_err(|_| TargetError::TooLarge)?;
    place
        .try_reserve_exact(length)
        .map_err(|_| TargetError::TooLarge)
}

/// Goes on with something that waits for the connection, and with the connection.
async fn drive<T>(
    connection: &mut Option<Connection<Pipe, Content>>,
    work: impl Future<Output = T>,
) -> T {
    let mut work = pin!(work);
    poll_fn(|cx| {
        let running = connection.as_mut();
        if running.is_some_and(|running| Pin::new(running).poll(cx).is_ready()) {
            // It must not be asked again. If it has failed, the work knows it.
            *connection = None;
        }
        work.as_mut().poll(cx)
    })
    .await
}

fn failure(error: &hyper::Error) -> TargetError {
    if error.is_parse() || error.is_user() {
        return TargetError::Refused;
    }
    let mut source = error.source();
    while let Some(error) = source {
        if let Some(error) = error.downcast_ref::<io::Error>() {
            return match tls::failure(error) {
                // The certificate was right. What is wrong now is something else.
                TargetError::Certificate => TargetError::Refused,
                // What the library or a limit here has found wrong in the answer.
                _ if matches!(
                    error.kind(),
                    io::ErrorKind::InvalidData | io::ErrorKind::InvalidInput
                ) =>
                {
                    TargetError::Refused
                }
                failure => failure,
            };
        }
        source = error.source();
    }
    TargetError::NotReachable
}

/// The content of a request.
struct Content {
    rest: Bytes,
    /// So much of it is still sent.
    allowed: usize,
    meter: Meter,
}

impl Content {
    fn new(content: Bytes, stops_after: Option<usize>, meter: &Meter) -> Self {
        let this = Self {
            allowed: stops_after.unwrap_or(content.len()).min(content.len()),
            rest: content,
            meter: meter.clone(),
        };
        this.note_end();
        this
    }

    fn note_end(&self) {
        if self.allowed == 0 {
            self.meter.set_handed_over();
        }
    }
}

impl Body for Content {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<core::result::Result<Frame<Bytes>, Infallible>>> {
        let this = self.get_mut();
        if this.rest.is_empty() {
            return Poll::Ready(None);
        }
        if this.allowed == 0 {
            // Nothing wakes this up any more. Whoever wants a request that stops in
            // its middle ends the connection.
            return Poll::Pending;
        }
        let size = this.allowed.min(PIECE);
        let piece = this.rest.split_to(size);
        this.allowed = this.allowed.saturating_sub(size);
        this.note_end();
        Poll::Ready(Some(Ok(Frame::data(piece))))
    }

    fn is_end_stream(&self) -> bool {
        self.rest.is_empty()
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(u64::try_from(self.rest.len()).unwrap_or(u64::MAX))
    }
}
