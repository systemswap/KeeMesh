//! Requests that change something, and what is certain when something goes wrong
//! (SYNC-29b).

use std::{
    io::{Read, Write},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use keemesh_sync::{
    setup::Patience,
    target::{Condition, Control, Existing, Place, Result, Target, TargetError, Version},
    webdav::WebDav,
};

use crate::{
    disk::list,
    server::{Server, target},
    support::{
        control::User,
        http::{Answer, Stream, read_head},
    },
};

type Change = fn(&mut WebDav, &User) -> Result<()>;

fn write(target: &mut WebDav, user: &User) -> Result<()> {
    target.write(Place::Database, b"content", Condition::IfMissing, user)
}

/// Every request that changes something.
const CHANGES: [(&str, Change); 5] = [
    ("PUT", write),
    ("PUT", |target, user| {
        let version = Version {
            value: "\"1\"".to_owned(),
            is_weak: false,
        };
        let condition = Condition::IfVersion(&version);
        target.write(Place::Database, b"content", condition, user)
    }),
    ("MOVE", |target, user| {
        let from = Place::Beside("new");
        target.rename(from, Place::Database, Existing::Replace, user)
    }),
    ("MOVE", |target, user| {
        let to = Place::Beside("damaged");
        target.rename(Place::Database, to, Existing::Keep, user)
    }),
    ("DELETE", |target, user| {
        target.delete(Place::Beside("new"), user)
    }),
];

/// The number of bytes that a request has.
fn length_of(change: Change) -> usize {
    let length = Arc::new(Mutex::new(0));
    let seen = Arc::clone(&length);
    let server = Server::new(None, move |visit| {
        let mut counted = Counted(&mut *visit.stream, 0);
        let head = read_head(&mut counted).unwrap();
        let rest = head
            .header("Content-Length")
            .map_or(0, |it| it.parse().unwrap());
        *seen.lock().unwrap() = counted.1 + rest;
        visit.stream.read_exact(&mut vec![0; rest]).unwrap();
        Answer::new(204).send(&mut *visit.stream);
    });
    change(&mut server.target(), &User::new()).unwrap();
    let length = *length.lock().unwrap();
    assert!(length > 100);
    length
}

struct Counted<'a>(&'a mut dyn Stream, usize);

impl Read for Counted<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.0.read(buffer)?;
        self.1 += count;
        Ok(count)
    }
}

impl Write for Counted<'_> {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        self.0.write(buffer)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

/// The most important promise: from the first byte on, only an answer tells what
/// has happened. The connection ends at many places in the request, also after
/// the first byte and before the last one.
#[test]
fn the_connection_ends_while_a_request_is_sent() {
    for (method, change) in CHANGES {
        let length = length_of(change);
        for end in (1..length).step_by(13).chain([length - 1, length]) {
            let server = Server::new(None, move |visit| {
                visit.stream.read_exact(&mut vec![0; end]).unwrap();
            });
            let result = change(&mut server.target(), &User::new());
            assert_eq!(result, Err(TargetError::Unknown), "{method} {end}");
            // It is not sent again by itself. The first one can still be on its
            // way.
            assert_eq!(server.connections(), 1, "{method} {end}");
        }
    }
}

/// The request has arrived, and the answer has not, or not as a whole.
#[test]
fn the_connection_ends_while_an_answer_comes() {
    let answer = b"HTTP/1.1 201 Created\r\nContent-Length: 2\r\n\r\nok";
    let head = answer.len() - 2;
    for (method, change) in CHANGES {
        for end in 0..=answer.len() {
            let server = Server::new(None, move |visit| {
                visit.request();
                visit.stream.write_all(&answer[..end]).unwrap();
            });
            let result = change(&mut server.target(), &User::new());
            // The status is in the head. The rest says nothing new.
            let expected = if end < head {
                Err(TargetError::Unknown)
            } else {
                Ok(())
            };
            assert_eq!(result, expected, "{method} {end}");
            assert_eq!(server.connections(), 1, "{method} {end}");
        }
    }
}

/// Nobody is there. This is certain.
#[test]
fn without_a_connection_nothing_was_sent() {
    // Bound, but nobody listens. So no other program gets the port.
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let port = socket.local_addr().unwrap().port();
    let address = format!("http://127.0.0.1:{port}/a.kdbx");
    for (method, change) in CHANGES {
        let route = keemesh_sync::webdav::Route {
            address: keemesh_sync::webdav::Address::parse(&address).unwrap(),
            trust: keemesh_sync::tls::Trust::Authorities,
            checks_versions: true,
            writes_in_place: true,
        };
        let result = change(&mut target(vec![route], None), &User::new());
        assert_eq!(result, Err(TargetError::NotReachable), "{method}");
    }
}

/// Garbage after the request is no answer either.
#[test]
fn an_answer_that_makes_no_sense_says_nothing() {
    for answer in ["hello\r\n\r\n", "HTTP/1.1 xyz\r\n\r\n", "\0\0\0\0"] {
        for (method, change) in CHANGES {
            let server = Server::new(None, move |visit| {
                visit.request();
                visit.stream.write_all(answer.as_bytes()).unwrap();
            });
            let result = change(&mut server.target(), &User::new());
            assert_eq!(result, Err(TargetError::Unknown), "{method} {answer:?}");
        }
    }
    // Preliminary answers without an end.
    let server = Server::new(None, |visit| {
        visit.request();
        while visit
            .stream
            .write_all(b"HTTP/1.1 100 Continue\r\n\r\n")
            .is_ok()
        {}
    });
    let result = write(&mut server.target(), &User::new());
    assert_eq!(result, Err(TargetError::Unknown));
}

/// The server has the request and says nothing.
#[test]
fn silence_after_a_request() {
    for (method, change) in CHANGES {
        let server = Server::new(None, |visit| {
            visit.request();
            let _ = visit.stream.read(&mut [0]);
        });
        let (mut target, user) = (server.target(), User::new());
        let has_arrived = || !server.requests().is_empty();
        let result = user.hurry(has_arrived, || change(&mut target, &user));
        assert_eq!(result, Err(TargetError::Unknown), "{method}");
    }
}

/// The user cancels before anything was sent, and after it.
#[test]
fn a_change_can_be_cancelled() {
    for (method, change) in CHANGES {
        let user = User::new();
        let clicked = user.clone();
        let server = Server::new(None, move |visit| {
            visit.request();
            clicked.cancel();
            // The answer comes after the cancellation, and nobody hears it.
            let _ = visit.stream.read(&mut [0]);
            Answer::new(204).send(&mut *visit.stream);
        });
        let mut target = server.target();
        let result = change(&mut target, &user);
        assert_eq!(result, Err(TargetError::Unknown), "{method}");

        let result = change(&mut target, &user);
        assert_eq!(result, Err(TargetError::Cancelled), "{method}");
        assert_eq!(server.connections(), 1);
    }
}

/// After a call has given up, no rest of the request goes out any more. The
/// server reads nothing at first, so most of it is still waiting then.
#[test]
fn what_was_not_sent_yet_is_thrown_away() {
    let received = Arc::new(Mutex::new(None));
    let (seen, over) = (Arc::clone(&received), Arc::new(Mutex::new(false)));
    let is_over = Arc::clone(&over);
    let server = Server::new(None, move |visit| {
        while !*is_over.lock().unwrap() {
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut content = Vec::new();
        let end = visit.stream.read_to_end(&mut content);
        *seen.lock().unwrap() = Some(end.is_err());
    });
    let (mut target, user) = (server.target(), User::new());
    let content = vec![1; 20_000_000];
    let result = user.hurry(
        || server.connections() == 1,
        || target.write(Place::Database, &content, Condition::IfMissing, &user),
    );
    assert_eq!(result, Err(TargetError::Unknown));
    *over.lock().unwrap() = true;
    let start = Instant::now();
    let was_broken_off = loop {
        if let Some(was_broken_off) = *received.lock().unwrap() {
            break was_broken_off;
        }
        assert!(start.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(5));
    };
    // Not a normal end, after which the server could take the part for the whole.
    assert!(was_broken_off);
}

/// A slow server is not a silent one: as long as it takes something, the upload
/// goes on.
#[test]
fn a_slow_upload_is_not_given_up() {
    let user = User::new();
    let clock = user.clone();
    let server = Server::new(None, move |visit| {
        let head = read_head(&mut *visit.stream).unwrap();
        let mut left: usize = head.header("Content-Length").unwrap().parse().unwrap();
        let mut buffer = vec![0; 100_000];
        while left > 0 {
            // What the system keeps for the server is taken in larger steps than
            // these, so it does not always see something move.
            clock.wait(Patience::default().silence / 12);
            std::thread::sleep(Duration::from_millis(60));
            let count = visit.stream.read(&mut buffer).unwrap();
            assert!(count > 0);
            left -= count;
        }
        Answer::new(201).send(&mut *visit.stream);
    });
    let content = vec![1; 3_000_000];
    let mut target = server.target();
    let result = target.write(Place::Database, &content, Condition::IfMissing, &user);
    assert_eq!(result, Ok(()));
    assert!(user.uptime() > Patience::default().silence * 2);
}

/// The server decides by the head of the request and does not wait for the
/// content. A refusal is certain then. A success is not: it cannot have written
/// what it has not got.
#[test]
fn an_answer_before_the_end_of_the_request() {
    for (status, expected) in [
        (412, Err(TargetError::Changed)),
        (401, Err(TargetError::SignInRefused)),
        (413, Err(TargetError::TooLarge)),
        (507, Err(TargetError::Full)),
        (201, Err(TargetError::Unknown)),
        (204, Err(TargetError::Unknown)),
        (500, Err(TargetError::Unknown)),
    ] {
        let server = Server::new(None, move |visit| {
            read_head(&mut *visit.stream).unwrap();
            Answer::new(status).send(&mut *visit.stream);
            let _ = visit.stream.read_to_end(&mut Vec::new());
        });
        let content = vec![1; 20_000_000];
        let result = server.target().write(
            Place::Database,
            &content,
            Condition::IfMissing,
            &User::new(),
        );
        assert_eq!(result, expected, "{status}");
    }
}

/// What every status means for every change. Whatever does not say for certain
/// that nothing was done means that nobody knows.
#[test]
fn the_status_of_an_answer_to_a_change() {
    use TargetError as E;
    for (status, expected) in [
        (200, Ok(())),
        (201, Ok(())),
        (204, Ok(())),
        (202, Err(E::Unknown)),
        (207, Err(E::Unknown)),
        (301, Err(E::Refused)),
        (302, Err(E::Unknown)),
        (303, Err(E::Unknown)),
        (307, Err(E::Refused)),
        (308, Err(E::Refused)),
        (400, Err(E::Refused)),
        (401, Err(E::SignInRefused)),
        (403, Err(E::NotAllowed)),
        (405, Err(E::NotAllowed)),
        (408, Err(E::Unknown)),
        (413, Err(E::TooLarge)),
        (423, Err(E::Busy(Duration::ZERO))),
        (500, Err(E::Unknown)),
        (501, Err(E::Refused)),
        (502, Err(E::Unknown)),
        (503, Err(E::Unknown)),
        (504, Err(E::Unknown)),
        (507, Err(E::Full)),
    ] {
        for (method, change) in CHANGES {
            let server = Server::answering(move |_| {
                Answer::new(status).with("Location", "http://127.0.0.1/")
            });
            let result = change(&mut server.target(), &User::new());
            let expected = match (method, status) {
                ("MOVE", 405 | 501) => Err(E::CannotRename),
                _ => expected,
            };
            assert_eq!(result, expected, "{method} {status}");
            assert_eq!(server.connections(), 1, "{method} {status}");
        }
    }
}

/// The folder can be missing, and then the user has to know that.
#[test]
fn a_write_to_a_folder_that_is_not_there() {
    let folder = "<d:response><d:href>/my%20folder/</d:href><d:propstat><d:prop>\
                  <d:resourcetype><d:collection/></d:resourcetype></d:prop>\
                  <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>";
    for status in [404, 409] {
        for (is_there, expected) in [(true, TargetError::Refused), (false, TargetError::NoFolder)] {
            let server = Server::answering(move |request| match request.method.as_str() {
                "PROPFIND" if is_there => list(folder),
                "PROPFIND" => Answer::new(404),
                _ => Answer::new(status),
            });
            let result = write(&mut server.target(), &User::new());
            assert_eq!(result, Err(expected));
            assert_eq!(server.methods(), ["PUT", "PROPFIND"]);
        }
    }
}
