//! Answers to questions that are wrong, cut off or endless.

use std::{
    io::{Read, Write},
    time::Duration,
};

use keemesh_sync::{
    setup::Patience,
    target::{Control, Folder, Place, Target, TargetError},
};

use crate::{
    disk::list,
    server::Server,
    support::{control::User, http::Answer},
};

const LIMIT: u64 = 1000;

/// What a load gives if the server sends these bytes and closes the connection.
fn load_from(bytes: impl Into<Vec<u8>>) -> Result<Vec<u8>, TargetError> {
    let bytes = bytes.into();
    let server = Server::new(None, move |visit| {
        visit.request();
        let _ = visit.stream.write_all(&bytes);
    });
    let result = server.target().load(Place::Database, LIMIT, &User::new());
    // Nothing is tried a second time.
    assert_eq!(server.connections(), 1);
    result
}

#[test]
fn the_usual_ways_to_send_a_content() {
    for answer in [
        "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n12345",
        "HTTP/1.0 200 OK\r\nContent-Length: 5\r\n\r\n12345",
        "HTTP/1.1 200 OK\r\nContent-Length: 5\r\nContent-Encoding: identity\r\n\r\n12345",
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n12\r\n3;x=y\r\n345\r\n0\r\n\r\n",
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\n12345\r\n0\r\nX: y\r\n\r\n",
        "HTTP/1.1 102 Processing\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n12345",
        // More than announced belongs to nothing.
        "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n1234567",
    ] {
        assert_eq!(
            load_from(answer).as_deref(),
            Ok(b"12345".as_slice()),
            "{answer}"
        );
    }
}

/// Whatever ends too early is not the file. Its end could be missing without
/// anybody noticing.
#[test]
fn a_part_of_an_answer_is_no_content() {
    for answer in [
        "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n12345",
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n12\r\n3\r\n345\r\n0\r\n\r\n",
    ] {
        for end in 0..answer.len() {
            let result = load_from(&answer.as_bytes()[..end]);
            assert_eq!(result, Err(TargetError::NotReachable), "{end}");
        }
    }
}

#[test]
fn answers_that_make_no_sense() {
    let head = "HTTP/1.1 200 OK\r\n";
    for answer in [
        "hello".to_owned(),
        "SSH-2.0-x\r\n".to_owned(),
        "HTTP/9.9 200 OK\r\n\r\n".to_owned(),
        "HTTP/1.1 abc\r\n\r\n".to_owned(),
        format!("{head}Content-Length: x\r\n\r\n12345"),
        format!("{head}Content-Length: -5\r\n\r\n12345"),
        format!("{head}Content-Length: 5\r\nContent-Length: 4\r\n\r\n12345"),
        format!("{head}Transfer-Encoding: chunked\r\n\r\nzz\r\n12345"),
        // The end of the connection could be the end of the file or an accident.
        format!("{head}\r\n12345"),
        "HTTP/1.0 200 OK\r\n\r\n12345".to_owned(),
        // Compressed, although this was not asked for (NET-17).
        format!("{head}Content-Length: 5\r\nContent-Encoding: gzip\r\n\r\n12345"),
        format!("{head}Content-Length: 5\r\nContent-Encoding: br, gzip\r\n\r\n12345"),
        format!("{head}Transfer-Encoding: gzip, chunked\r\n\r\n5\r\n12345\r\n0\r\n\r\n"),
        // Not the file.
        "HTTP/1.1 204 No Content\r\n\r\n".to_owned(),
        "HTTP/1.1 206 Partial Content\r\nContent-Length: 5\r\n\r\n12345".to_owned(),
        "HTTP/1.1 304 Not Modified\r\n\r\n".to_owned(),
    ] {
        assert_eq!(
            load_from(answer.clone()),
            Err(TargetError::Refused),
            "{answer}"
        );
    }
}

/// What a server says about the size is only used to stop early.
#[test]
fn a_file_that_is_too_large() {
    let content = "x".repeat(1001);
    for answer in [
        format!("HTTP/1.1 200 OK\r\nContent-Length: 1001\r\n\r\n{content}"),
        // The content never comes, but the size is known.
        "HTTP/1.1 200 OK\r\nContent-Length: 1001\r\n\r\n".to_owned(),
        "HTTP/1.1 200 OK\r\nContent-Length: 1844674407370955161\r\n\r\n".to_owned(),
        format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3e9\r\n{content}\r\n"),
    ] {
        let result = load_from(answer);
        assert_eq!(result, Err(TargetError::TooLarge));
    }
    let content = &content[1..];
    let answer = format!("HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n{content}");
    assert_eq!(load_from(answer).unwrap().len(), 1000);
}

/// A server that does not stop. Every one of these would fill the memory or take
/// for ever.
///
/// It gives up after much more than what has to be read. Without the limits the
/// test shall fail, and not take the memory of the computer.
#[test]
fn answers_without_an_end() {
    const ENOUGH: usize = 64 * 1024 * 1024;
    let chunked = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n";
    for (start, again, expected) in [
        (
            chunked,
            "1000\r\n".to_owned() + &"x".repeat(4096) + "\r\n",
            TargetError::TooLarge,
        ),
        (
            "",
            "HTTP/1.1 100 Continue\r\n\r\n".repeat(100),
            TargetError::Refused,
        ),
        (
            "HTTP/1.1 200 OK\r\n",
            "X: y\r\n".repeat(100),
            TargetError::Refused,
        ),
        (
            "HTTP/1.1 200 OK\r\nX: ",
            "y".repeat(1000),
            TargetError::Refused,
        ),
        ("", "y".repeat(1000), TargetError::Refused),
    ] {
        let server = Server::new(None, move |visit| {
            visit.request();
            let _ = visit.stream.write_all(start.as_bytes());
            for _ in 0..ENOUGH / again.len() {
                if visit.stream.write_all(again.as_bytes()).is_err() {
                    break;
                }
            }
        });
        let result = server.target().load(Place::Database, LIMIT, &User::new());
        assert_eq!(result, Err(expected), "{start}");
    }
}

/// The server accepts the connection and says nothing more, at any place. As
/// long as something comes, it is not silent, however long the whole takes.
#[test]
fn a_server_that_falls_silent() {
    let answer = "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n12345";
    for end in [0, 10, answer.len() - 1] {
        let server = Server::new(None, move |visit| {
            visit.request();
            visit.stream.write_all(&answer.as_bytes()[..end]).unwrap();
            // Until the other end gives up.
            let _ = visit.stream.read(&mut [0]);
        });
        let (mut target, user) = (server.target(), User::new());
        let result = user.hurry(
            || server.connections() == 1,
            || target.load(Place::Database, LIMIT, &user),
        );
        assert_eq!(result, Err(TargetError::NotReachable), "{end}");
    }

    // The next byte comes when a third of the patience is over.
    let user = User::new();
    let clock = user.clone();
    let server = Server::new(None, move |visit| {
        visit.request();
        for byte in answer.as_bytes() {
            clock.wait(Patience::default().silence / 3);
            visit.stream.write_all(&[*byte]).unwrap();
            std::thread::sleep(Duration::from_millis(15));
        }
    });
    let result = server.target().load(Place::Database, LIMIT, &user);
    assert_eq!(result.as_deref(), Ok(b"12345".as_slice()));
    assert!(user.uptime() > Patience::default().silence * 10);
}

/// Wherever a server sends the client: it does not go there, and it does not take
/// the page for the file (NET-11).
#[test]
fn redirections_are_not_followed() {
    let other = Server::answering(|_| Answer::new(200).content("elsewhere"));
    for status in [300, 301, 302, 303, 307, 308] {
        for place in [
            format!("http://127.0.0.1:{}/a.kdbx", other.port()),
            "/my%20folder/other.kdbx".to_owned(),
            "http://localhost/".to_owned(),
        ] {
            let server = Server::answering(move |_| {
                Answer::new(status)
                    .with("Location", &*place)
                    .content("moved")
            });
            let mut target = server.target();
            let user = User::new();
            let result = target.load(Place::Database, LIMIT, &user);
            assert_eq!(result, Err(TargetError::Refused));
            let look = target.look(Place::Database, &user);
            assert_eq!(look.unwrap_err(), TargetError::Refused);
            assert_eq!(server.connections(), 2);
        }
    }
    assert_eq!(other.connections(), 0);
}

#[test]
fn the_status_of_an_answer() {
    for (status, expected) in [
        (400, TargetError::Refused),
        (401, TargetError::SignInRefused),
        (403, TargetError::NotAllowed),
        (404, TargetError::Missing),
        (410, TargetError::Missing),
        (423, TargetError::Busy(Duration::ZERO)),
        (500, TargetError::Refused),
        (502, TargetError::NotReachable),
        (503, TargetError::NotReachable),
    ] {
        let server = Server::answering(move |_| Answer::new(status).content("a page"));
        let result = server.target().load(Place::Database, LIMIT, &User::new());
        assert_eq!(result, Err(expected), "{status}");
        let list = server.target().list(Folder::OfDatabase, &User::new());
        let expected = match expected {
            TargetError::Missing => TargetError::NoFolder,
            other => other,
        };
        assert_eq!(list.unwrap_err(), expected, "{status}");
    }
}

/// A cancellation works at once, although the server is still sending.
#[test]
fn a_question_can_be_cancelled() {
    let user = User::new();
    let clicked = user.clone();
    let server = Server::new(None, move |visit| {
        visit.request();
        let head = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n";
        visit.stream.write_all(head.as_bytes()).unwrap();
        clicked.cancel();
        while visit.stream.write_all(b"1\r\nx\r\n").is_ok() {
            std::thread::sleep(Duration::from_millis(5));
        }
    });
    let mut target = server.target();
    let result = target.load(Place::Database, u64::MAX, &user);
    assert_eq!(result, Err(TargetError::Cancelled));
    // From now on nothing is sent at all.
    let result = target.load(Place::Database, LIMIT, &user);
    assert_eq!(result, Err(TargetError::Cancelled));
    assert_eq!(server.connections(), 1);
}

/// The answer to a look has to be about the file.
#[test]
fn an_answer_about_something_else() {
    let item = |address: &str, properties: &str| {
        format!(
            "<d:response><d:href>{address}</d:href><d:propstat><d:prop>{properties}</d:prop>\
             <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"
        )
    };
    let size = "<d:getcontentlength>5</d:getcontentlength>";
    let folder = "<d:resourcetype><d:collection/></d:resourcetype>";
    let own = "/my%20folder/a%20b.kdbx";
    let look = |items: String| {
        let server = Server::answering(move |_| list(&items));
        let look = server.target().look(Place::Database, &User::new());
        look.map(|look| look.unwrap().attributes.size)
    };
    let refused = Err(TargetError::Refused);
    assert_eq!(look(item(own, size)), Ok(Some(5)));
    assert_eq!(look(item(own, "")), Ok(None));
    // With others in front, for example the folder.
    let more = item("/my%20folder/", folder) + &item("/my%20folder/x", "") + &item(own, size);
    assert_eq!(look(more), Ok(Some(5)));
    assert_eq!(look(String::new()), refused);
    assert_eq!(look(item("/my%20folder/A%20b.kdbx", size)), refused);
    assert_eq!(look(item("/my%20folder/", folder)), refused);
    // A folder where the database should be.
    assert_eq!(look(item(&format!("{own}/"), folder)), refused);
    let forbidden = "<d:response><d:href>/my%20folder/a%20b.kdbx</d:href>\
                     <d:status>HTTP/1.1 403 Forbidden</d:status></d:response>";
    assert_eq!(look(forbidden.to_owned()), refused);
}

/// Another form of the status 404.
#[test]
fn a_file_can_be_missing_within_an_answer() {
    let server = Server::answering(|request| {
        let is_folder = request.path.ends_with('/');
        list(if is_folder {
            "<d:response><d:href>/my%20folder</d:href><d:propstat><d:prop><d:resourcetype>\
             <d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status>\
             </d:propstat></d:response>"
        } else {
            "<d:response><d:href>/my%20folder/a%20b.kdbx</d:href>\
             <d:status>HTTP/1.1 404 Not Found</d:status></d:response>"
        })
    });
    let look = server.target().look(Place::Database, &User::new());
    assert!(look.unwrap().is_none());
    assert_eq!(server.connections(), 2);
}

/// Without a clock nothing is proven, and that is said.
#[test]
fn a_server_does_not_have_to_tell_the_time() {
    for date in [
        None,
        Some("yesterday"),
        Some("Sun, 31 Jan 2027 14:05:59 GMT"),
    ] {
        let server = Server::answering(move |_| {
            let mut answer =
                list("<d:response><d:href>/my%20folder/a%20b.kdbx</d:href></d:response>");
            answer.headers.retain(|(name, _)| name != "Date");
            if let Some(date) = date {
                answer = answer.with("Date", date);
            }
            answer
        });
        let look = server.target().look(Place::Database, &User::new());
        let clock = look.unwrap().unwrap().clock;
        assert_eq!(clock.is_some(), date.is_some_and(|it| it.len() > 10));
    }
}
