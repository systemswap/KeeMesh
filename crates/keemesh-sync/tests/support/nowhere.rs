//! An address where nobody is.

use std::{net::SocketAddr, time::Duration};

use tokio::net::TcpSocket;

/// Something is bound to the address, so that no server of another test gets it. But
/// nothing listens there: every connection is refused at once.
pub(crate) struct Nowhere(TcpSocket);

impl Nowhere {
    pub(crate) fn new() -> Self {
        Self::at("127.0.0.1:0".parse().unwrap())
    }

    /// Takes the place of a server that has just ended.
    pub(crate) fn at(address: SocketAddr) -> Self {
        for _ in 0..10_000 {
            let socket = TcpSocket::new_v4().unwrap();
            // Connections of the server that are over must not be in the way.
            socket.set_reuseaddr(true).unwrap();
            if socket.bind(address).is_ok() {
                return Self(socket);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the server does not end");
    }

    pub(crate) fn address(&self) -> SocketAddr {
        self.0.local_addr().unwrap()
    }
}

/// An address from which nothing comes back, as when the user is in another
/// network. Only this system can be brought to that within one computer.
#[cfg(target_os = "linux")]
pub(crate) struct Silence {
    listener: tokio::net::TcpListener,
    _waiting: Vec<std::net::TcpStream>,
    _runtime: tokio::runtime::Runtime,
}

#[cfg(target_os = "linux")]
impl Silence {
    /// Nobody accepts a connection, and there is only room for one that waits.
    /// Requests for further ones are thrown away.
    pub(crate) fn new() -> Self {
        let runtime = tokio::runtime::Builder::new_current_thread();
        let runtime = { runtime }.enable_io().build().unwrap();
        let listener = runtime.block_on(async {
            let socket = TcpSocket::new_v4().unwrap();
            socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
            socket.listen(0).unwrap()
        });
        let address = listener.local_addr().unwrap();
        let connect = || std::net::TcpStream::connect_timeout(&address, Duration::from_millis(200));
        let waiting = std::iter::from_fn(|| connect().ok()).take(100).collect();
        Self {
            listener,
            _waiting: waiting,
            _runtime: runtime,
        }
    }

    pub(crate) fn address(&self) -> SocketAddr {
        self.listener.local_addr().unwrap()
    }
}
