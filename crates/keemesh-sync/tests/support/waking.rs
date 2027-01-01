//! Waking a thread that waits for connections.

use std::{
    io::Write,
    net::{SocketAddr, TcpStream},
    thread,
    time::{Duration, Instant},
};

/// A system is never without a free port for so long while something still goes on.
const AT_MOST: Duration = Duration::from_secs(20);

/// Connects to the thread that waits at this address, so that it goes on.
///
/// This needs a free port. The system remembers each one for a minute or more after its
/// connection has ended, and Windows has only 16384 of them for everybody, whatever they
/// connect to. The tests of this crate use more than twice as many. Without a connection the
/// thread would wait for ever, and nobody would learn why: so this is the end of all tests.
pub(crate) fn wake(address: SocketAddr) -> TcpStream {
    let begin = Instant::now();
    loop {
        match TcpStream::connect(address) {
            Ok(stream) => return stream,
            Err(_) if begin.elapsed() < AT_MOST => thread::sleep(Duration::from_millis(20)),
            Err(error) => {
                // `eprintln` would be kept until the end of the test, which never comes.
                let _ = writeln!(
                    std::io::stderr(),
                    "\na test takes too long: its server cannot be woken: {error}\n\
                     Is a port free? See `net.ipv4.ip_local_port_range` under Linux and\n\
                     `netsh int ipv4 show dynamicport tcp` under Windows."
                );
                std::process::exit(101);
            }
        }
    }
}
