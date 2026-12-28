//! The server's side of HTTP, as simple as possible and with every freedom to do
//! something wrong. It is written for these tests and shares nothing with the
//! code that is tested. It says nothing about how real servers behave.

use std::{
    io::{Read, Write},
    net::TcpStream,
    sync::Arc,
};

use keemesh_core::model::{CalendarTime, Time};
use keemesh_sync::target::Moment;
use rustls::{ServerConfig, ServerConnection, StreamOwned};

/// A connection, encrypted or not.
pub(crate) trait Stream: Read + Write + Send {}
impl<T: Read + Write + Send> Stream for T {}

/// Starts the encryption. The handshake happens with the first reading.
pub(crate) fn encrypted(
    stream: TcpStream,
    config: &Arc<ServerConfig>,
) -> StreamOwned<ServerConnection, TcpStream> {
    StreamOwned::new(ServerConnection::new(Arc::clone(config)).unwrap(), stream)
}

/// A request as it has arrived.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Request {
    pub(crate) method: String,
    pub(crate) path: String,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) content: Vec<u8>,
}

impl Request {
    /// The value of a header. It must not be there twice.
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        let mut found = self
            .headers
            .iter()
            .filter(|(it, _)| it.eq_ignore_ascii_case(name));
        let value = found.next().map(|(_, value)| value.as_str());
        assert!(found.next().is_none(), "{name} is there twice");
        value
    }
}

/// Reads the head of a request. `None` if the connection ends before it does.
pub(crate) fn read_head(stream: &mut dyn Stream) -> Option<Request> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        if stream.read(&mut byte).ok()? == 0 {
            return None;
        }
        head.push(byte[0]);
    }
    let head = String::from_utf8(head).expect("text in the head of a request");
    let mut lines = head.trim_end().split("\r\n");
    let first: Vec<&str> = lines.next()?.split(' ').collect();
    let [method, path, "HTTP/1.1"] = first[..] else {
        panic!("a wrong request: {first:?}");
    };
    let headers = lines.map(|line| {
        let (name, value) = line.split_once(": ").expect("a header");
        (name.to_owned(), value.to_owned())
    });
    Some(Request {
        method: method.to_owned(),
        path: path.to_owned(),
        headers: headers.collect(),
        content: Vec::new(),
    })
}

/// Reads a whole request. `None` if the connection ends before it does.
pub(crate) fn read_request(stream: &mut dyn Stream) -> Option<Request> {
    let mut request = read_head(stream)?;
    assert_eq!(request.header("Transfer-Encoding"), None);
    let length = request.header("Content-Length");
    let length = length.map_or(0, |length| length.parse().unwrap());
    request.content.resize(length, 0);
    stream.read_exact(&mut request.content).ok()?;
    Some(request)
}

/// An answer. The length of the content is added when it is written, unless it is
/// there already.
#[derive(Debug, Clone, Default)]
pub(crate) struct Answer {
    pub(crate) status: u16,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) content: Vec<u8>,
}

impl Answer {
    pub(crate) fn new(status: u16) -> Self {
        Self {
            status,
            ..Self::default()
        }
    }

    pub(crate) fn with(mut self, name: &str, value: impl Into<String>) -> Self {
        self.headers.push((name.to_owned(), value.into()));
        self
    }

    pub(crate) fn content(mut self, content: impl Into<Vec<u8>>) -> Self {
        self.content = content.into();
        self
    }

    /// The bytes that go out.
    pub(crate) fn bytes(&self) -> Vec<u8> {
        let mut head = format!("HTTP/1.1 {} Something\r\n", self.status);
        let mut has_length = false;
        for (name, value) in &self.headers {
            has_length |= ["content-length", "transfer-encoding"]
                .iter()
                .any(|it| name.eq_ignore_ascii_case(it));
            head += &format!("{name}: {value}\r\n");
        }
        if !has_length && self.status != 204 {
            head += &format!("Content-Length: {}\r\n", self.content.len());
        }
        head += "\r\n";
        [head.as_bytes(), &self.content].concat()
    }

    pub(crate) fn send(&self, stream: &mut dyn Stream) {
        // The other end may have gone away.
        let _ = stream.write_all(&self.bytes());
        let _ = stream.flush();
    }
}

/// A time in the form of a header (RFC 9110, section 5.6.7).
pub(crate) fn date(moment: Moment) -> String {
    let days = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let day = moment.seconds().div_euclid(24 * 60 * 60).rem_euclid(7);
    let CalendarTime {
        year,
        month,
        day: number,
        hour,
        minute,
        second,
    } = Time::from_unix(moment.seconds()).unwrap().calendar();
    format!(
        "{}, {number:02} {} {year} {hour:02}:{minute:02}:{second:02} GMT",
        days[usize::try_from(day).unwrap()],
        months[usize::from(month) - 1],
    )
}
