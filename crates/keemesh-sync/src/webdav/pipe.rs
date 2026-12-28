//! What HTTP reads from and writes to: a connection with or without encryption.

use std::{
    io,
    pin::Pin,
    task::{Context, Poll, ready},
};

use hyper::rt::ReadBufCursor;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio_rustls::client::TlsStream;

use super::address::Address;
use crate::{
    connection::{Line, Meter},
    target::{Result, TargetError},
    tls::Encryption,
};

/// Bytes that are read at once.
const READ_BUFFER: usize = 16 * 1024;

/// What requests are sent through and answers come from. If it is encrypted, the
/// server has shown the right certificate before this exists.
pub(super) struct Pipe {
    way: Way,
    meter: Meter,
    buffer: Vec<u8>,
}

enum Way {
    Plain(Line),
    Encrypted(Box<TlsStream<Line>>),
}

impl Pipe {
    /// Makes a connection ready for requests. With `encryption`, the server has to
    /// prove first that it is the right one.
    ///
    /// # Errors
    ///
    /// Those of [`Encryption::begin`].
    pub(super) async fn new(
        line: Line,
        address: &Address,
        encryption: Option<&Encryption>,
    ) -> Result<Self> {
        let meter = line.meter().clone();
        let way = match encryption {
            None => Way::Plain(line),
            Some(encryption) => {
                let server = address.server_name().ok_or(TargetError::Certificate)?;
                Way::Encrypted(Box::new(encryption.begin(server, line).await?))
            }
        };
        Ok(Self {
            way,
            meter,
            buffer: vec![0; READ_BUFFER],
        })
    }
}

/// Both kinds do the same, but have different types.
macro_rules! on_way {
    ($pipe:expr, $stream:ident => $call:expr) => {
        match &mut $pipe.way {
            Way::Plain($stream) => $call,
            Way::Encrypted($stream) => $call,
        }
    };
}

impl hyper::rt::Read for Pipe {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        mut target: ReadBufCursor<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let room = target.remaining().min(this.buffer.len());
        let mut buffer = ReadBuf::new(this.buffer.get_mut(..room).unwrap_or_default());
        ready!(on_way!(this, stream => Pin::new(stream).poll_read(cx, &mut buffer)))?;
        this.meter.take_room(buffer.filled().len())?;
        target.put_slice(buffer.filled());
        Poll::Ready(Ok(()))
    }
}

impl hyper::rt::Write for Pipe {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        // Before the attempt, not after it: an error does not tell whether
        // something has left the device.
        this.meter.set_begun(true);
        on_way!(this, stream => Pin::new(stream).poll_write(cx, bytes))
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        on_way!(this, stream => Pin::new(stream).poll_flush(cx))
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        on_way!(this, stream => Pin::new(stream).poll_shutdown(cx))
    }
}
