//! Reading from a connection that another thread can end.
//!
//! Under Linux a thread that reads wakes up if another one shuts the connection down. Under
//! Windows it goes on waiting as long as the other side leaves the connection open. A limit
//! for the time of a read is no way out there: once it has passed, Windows leaves open in
//! which state the connection is, and bytes that arrive at that moment can be lost.

use std::{
    io::{ErrorKind, Result, Write},
    net::TcpStream,
    thread,
    time::Duration,
};

/// How often it is only somebody else's turn before a thread sleeps.
const PATIENCE: u32 = 50;
const MOMENT: Duration = Duration::from_micros(200);

/// Lets time pass until something can have changed.
fn wait(turn: u32) {
    if turn < PATIENCE {
        thread::yield_now();
    } else {
        thread::sleep(MOMENT);
    }
}

/// Waits until the next read returns at once, be it with bytes, with the end or with an
/// error. `false` if `is_over` says before that nobody wants to read any more.
///
/// From then on the connection does not wait by itself, so [`send`] has to write to it.
pub(crate) fn has_more(stream: &TcpStream, is_over: impl Fn() -> bool) -> bool {
    if !cfg!(windows) {
        return true;
    }
    stream.set_nonblocking(true).unwrap();
    for turn in 0.. {
        match stream.peek(&mut [0]) {
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                if is_over() {
                    return false;
                }
                wait(turn);
            }
            _ => break,
        }
    }
    true
}

/// Writes everything, also to a connection that does not wait by itself.
pub(crate) fn send(mut stream: &TcpStream, mut bytes: &[u8]) -> Result<()> {
    let mut turn = 0;
    while !bytes.is_empty() {
        match stream.write(bytes) {
            Ok(0) => return Err(ErrorKind::WriteZero.into()),
            Ok(count) => {
                bytes = &bytes[count..];
                turn = 0;
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                wait(turn);
                turn = turn.saturating_add(1);
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}
