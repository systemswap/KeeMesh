//! What the library sends its messages through and gets the answers from.
//!
//! It is our own for four reasons: it knows whether a request has begun to leave
//! the device, it limits what a server can send, it lets no compressed message
//! through, and it hears the time of the server, which the library drops.

use std::{
    io,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use smb2::{
    msg::{
        header::{Header, PROTOCOL_ID},
        negotiate::NegotiateResponse,
    },
    pack::{ReadCursor, Unpack},
    transport::{TransportReceive, TransportSend},
    types::Command,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt, ReadHalf, WriteHalf, split};

use super::CHUNK;
use crate::connection::{Line, Meter};

/// Largest message that a server can send: the longest piece of a file and
/// everything around it.
const MAX_MESSAGE: usize = CHUNK + 4 * 1024;

/// The start of an encrypted message ([MS-SMB2], section 2.2.41).
const ENCRYPTED: [u8; 4] = [0xFD, b'S', b'M', b'B'];

/// What was noticed on the way that the library does not say.
#[derive(Debug, Clone, Default)]
pub(super) struct Notes(Arc<Mutex<Noted>>);

#[derive(Debug, Default)]
struct Noted {
    time: Option<u64>,
    is_garbled: bool,
}

impl Notes {
    fn lock(&self) -> MutexGuard<'_, Noted> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The time that the server has given at the beginning, as it has written it.
    pub(super) fn time(&self) -> Option<u64> {
        self.lock().time
    }

    /// Whether the connection has ended because the server has sent something
    /// that makes no sense.
    pub(super) fn is_garbled(&self) -> bool {
        self.lock().is_garbled
    }

    /// Takes the time from the first answer. Every later one is signed or
    /// encrypted and has none.
    fn read(&self, message: &[u8]) {
        if self.time().is_some() {
            return;
        }
        let mut cursor = ReadCursor::new(message);
        let is_right = Header::unpack(&mut cursor)
            .is_ok_and(|header| header.command == Command::Negotiate && header.status.0 == 0);
        if is_right && let Ok(answer) = NegotiateResponse::unpack(&mut cursor) {
            self.lock().time = Some(answer.system_time);
        }
    }
}

/// Prepares a connection for the library.
pub(super) fn over(line: Line, meter: &Meter) -> (Sender, Receiver, Notes) {
    let (reader, writer) = split(line);
    let notes = Notes::default();
    let sender = Sender {
        writer: tokio::sync::Mutex::new(writer),
        meter: meter.clone(),
    };
    let receiver = Receiver {
        reader: tokio::sync::Mutex::new(reader),
        meter: meter.clone(),
        notes: notes.clone(),
    };
    (sender, receiver, notes)
}

/// Every message has its length in front of it ([MS-SMB2], section 2.1).
pub(super) struct Sender {
    writer: tokio::sync::Mutex<WriteHalf<Line>>,
    meter: Meter,
}

#[async_trait::async_trait]
impl TransportSend for Sender {
    async fn send(&self, message: &[u8]) -> smb2::Result<()> {
        let length = u32::try_from(message.len()).ok();
        let length = length.filter(|length| *length < 1 << 24);
        let length = length.ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        let mut writer = self.writer.lock().await;
        self.meter.set_begun(true);
        writer.write_all(&length.to_be_bytes()).await?;
        writer.write_all(message).await?;
        writer.flush().await?;
        Ok(())
    }
}

pub(super) struct Receiver {
    reader: tokio::sync::Mutex<ReadHalf<Line>>,
    meter: Meter,
    notes: Notes,
}

impl Receiver {
    async fn next(&self) -> io::Result<Vec<u8>> {
        let mut reader = self.reader.lock().await;
        let mut length = [0; 4];
        reader.read_exact(&mut length).await?;
        let length = usize::try_from(u32::from_be_bytes(length)).unwrap_or(usize::MAX);
        // The first byte is the kind of the message and has to be zero, so
        // everything else is too long.
        if length > MAX_MESSAGE {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.meter.take_room(length.saturating_add(4))?;
        let mut message = Vec::new();
        message
            .try_reserve_exact(length)
            .map_err(|_| io::ErrorKind::InvalidData)?;
        message.resize(length, 0);
        reader.read_exact(&mut message).await?;
        // The library unpacks a compressed message even if nobody has asked for
        // one, and before it knows from whom it is.
        if !message.starts_with(&PROTOCOL_ID) && !message.starts_with(&ENCRYPTED) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.notes.read(&message);
        Ok(message)
    }
}

#[async_trait::async_trait]
impl TransportReceive for Receiver {
    async fn receive(&self) -> smb2::Result<Vec<u8>> {
        let message = self.next().await;
        if let Err(error) = &message
            && error.kind() == io::ErrorKind::InvalidData
        {
            self.notes.lock().is_garbled = true;
        }
        Ok(message?)
    }
}
