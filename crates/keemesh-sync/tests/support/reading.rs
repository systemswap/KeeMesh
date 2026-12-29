//! Reading from a connection that another thread can end.

use std::{io::ErrorKind, net::TcpStream, time::Duration};

/// How long it takes at most until the end is noticed.
const MOMENT: Duration = Duration::from_millis(20);

/// Waits until the next read returns at once, be it with bytes, with the end or with an
/// error. `false` if `is_over` says before that nobody wants to read any more.
///
/// Under Linux a thread that reads wakes up if another one shuts the connection down. Under
/// Windows it goes on waiting as long as the other side leaves the connection open.
pub(crate) fn has_more(stream: &TcpStream, is_over: impl Fn() -> bool) -> bool {
    stream.set_read_timeout(Some(MOMENT)).unwrap();
    loop {
        // Only a look: a read that is given up could lose what arrives at that moment.
        match stream.peek(&mut [0]) {
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                if is_over() {
                    return false;
                }
            }
            _ => return true,
        }
    }
}
