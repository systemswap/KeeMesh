//! Signing in: once, with the right method, and never again after a refusal
//! (NET-24).

use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use keemesh_sync::{
    setup::Patience,
    target::{Condition, Existing, Folder, Place, Target, TargetError},
    tls::Trust,
    webdav::{Login, WebDav, wants_readable_password},
};
use md5::Digest as _;

use crate::{
    certificates::nas,
    disk::{Disk, Quirks},
    server::{PATH, Server},
    support::{
        certificate::Version,
        control::User,
        http::{Answer, Request},
    },
};

const NAME: &str = "Jörg";
const PASSWORD: &str = "secret: \"wörd\"";
/// Both with a colon between them, in Base64.
const BASIC: &str = "Basic SsO2cmc6c2VjcmV0OiAid8O2cmQi";

fn login() -> Login {
    Login::new(NAME.to_owned(), PASSWORD.to_owned().into()).unwrap()
}

/// Checks a login with Digest, written after RFC 7616 and independently of the
/// code that is tested. Every nonce is accepted once.
struct Guard {
    nonces: Mutex<(u32, Vec<String>)>,
}

impl Guard {
    fn new() -> Self {
        Self {
            nonces: Mutex::default(),
        }
    }

    fn challenge(&self) -> Answer {
        let mut nonces = self.nonces.lock().unwrap();
        nonces.0 += 1;
        let nonce = format!("nonce-{}", nonces.0);
        nonces.1.push(nonce.clone());
        Answer::new(401).with(
            "WWW-Authenticate",
            format!("Digest realm=\"NAS\", qop=\"auth\", nonce=\"{nonce}\", opaque=\"x,y\""),
        )
    }

    fn allows(&self, request: &Request, password: &str) -> bool {
        let header = request.header("Authorization").unwrap();
        let fields: BTreeMap<&str, String> = header
            .strip_prefix("Digest ")
            .unwrap()
            .split(", ")
            .map(|field| field.split_once('=').unwrap())
            .map(|(name, value)| (name, value.trim_matches('"').replace("\\\"", "\"")))
            .collect();
        let of = |text: String| -> String {
            let sum = md5::Md5::digest(text.as_bytes());
            sum.iter().map(|byte| format!("{byte:02x}")).collect()
        };
        assert_eq!(fields["uri"], request.path);
        assert_eq!(fields["opaque"], "x,y");
        assert_eq!(fields["username"], NAME);
        assert_eq!(fields["nc"], "00000001");
        let mut nonces = self.nonces.lock().unwrap();
        let known = nonces.1.len();
        nonces.1.retain(|nonce| *nonce != fields["nonce"]);
        assert_eq!(nonces.1.len() + 1, known, "a nonce was used twice");
        let expected = of(format!(
            "{}:{}:00000001:{}:auth:{}",
            of(format!("{NAME}:NAS:{password}")),
            fields["nonce"],
            fields["cnonce"],
            of(format!("{}:{}", request.method, request.path)),
        ));
        fields["response"] == expected
    }
}

fn authorizations(server: &Server) -> Vec<Option<String>> {
    let requests = server.requests().into_iter();
    requests
        .map(|request| request.header("Authorization").map(str::to_owned))
        .collect()
}

fn whole_round(server: &Server, mut target: keemesh_sync::webdav::WebDav) {
    let user = User::new();
    let new = Place::Beside("new");
    target
        .write(new, b"1", Condition::IfMissing, &user)
        .unwrap();
    target
        .rename(new, Place::Database, Existing::Keep, &user)
        .unwrap();
    assert_eq!(target.load(Place::Database, 9, &user).unwrap(), b"1");
    let look = target.look(Place::Database, &user).unwrap();
    assert!(look.is_some());
    let list = target.list(Folder::OfDatabase, &user).unwrap();
    assert_eq!(list.items.len(), 1);
    target.delete(Place::Database, &user).unwrap();
    drop(server.requests());
}

/// Basic is only learned once. The first request has no login and nothing of
/// the real one in it.
#[test]
fn basic() {
    let disk = Disk::new(Quirks::default());
    let server = Server::answering(move |request| match request.header("Authorization") {
        None => Answer::new(401).with("WWW-Authenticate", "Basic realm=\"NAS\""),
        Some(BASIC) => disk.lock().unwrap().answer(request),
        Some(other) => panic!("{other}"),
    });
    whole_round(&server, server.target_for(login()));
    let all = authorizations(&server);
    assert_eq!(all[0], None);
    assert!(all[1..].iter().all(|it| it.as_deref() == Some(BASIC)));
    let first = &server.requests()[0];
    assert_eq!(
        (first.method.as_str(), first.path.as_str()),
        ("PROPFIND", "/my%20folder/")
    );
}

/// Every request with Digest has a question before it, and no server ever sees
/// the password.
#[test]
fn digest() {
    let disk = Disk::new(Quirks::default());
    let guard = Guard::new();
    let server = Server::answering(move |request| {
        if request.header("Authorization").is_none() {
            // Nothing of the change comes without a login.
            assert_eq!(request.method, "PROPFIND");
            guard.challenge()
        } else if guard.allows(request, PASSWORD) {
            disk.lock().unwrap().answer(request)
        } else {
            panic!("a wrong login: {request:?}");
        }
    });
    whole_round(&server, server.target_for(login()));
    let all = authorizations(&server);
    assert_eq!(all.len(), 12);
    for pair in all.chunks(2) {
        assert!(pair[0].is_none() && pair[1].is_some());
    }
}

/// Without encryption the password must not be readable if there is another way.
/// With it, Basic saves a request.
#[test]
fn the_better_method_is_chosen() {
    let offers = |answer: Answer| answer.with("WWW-Authenticate", "Basic realm=\"NAS\"");
    let seen = |is_encrypted: bool| {
        let guard = Guard::new();
        let identity = nas();
        let config = is_encrypted.then(|| identity.server(Version::Tls13));
        let server = Server::new(config, move |visit| {
            let request = visit.request().unwrap();
            let answer = match request.header("Authorization") {
                None => offers(guard.challenge()),
                Some(_) => Answer::new(200).content("1"),
            };
            answer.send(&mut *visit.stream);
        });
        let trust = if is_encrypted {
            identity.trust()
        } else {
            Trust::Authorities
        };
        let mut target = crate::server::target(vec![server.route(trust)], Some(login()));
        target.load(Place::Database, 9, &User::new()).unwrap();
        authorizations(&server).pop().unwrap().unwrap()
    };
    assert!(seen(false).starts_with("Digest "));
    assert_eq!(seen(true), BASIC);
}

/// After one refusal nothing is sent any more, whatever is called, so that the
/// server does not lock the device out.
#[test]
fn a_refused_login_is_never_tried_again() {
    for method in [
        "Basic realm=\"NAS\"",
        "Digest realm=\"NAS\", nonce=\"1\", stale=true",
    ] {
        let server = Server::answering(move |_| Answer::new(401).with("WWW-Authenticate", method));
        let mut target = server.target_for(login());
        let user = User::new();
        let refused = TargetError::SignInRefused;
        let write = target.write(Place::Database, b"1", Condition::IfMissing, &user);
        assert_eq!(write, Err(refused));
        assert_eq!(server.connections(), 2);

        assert_eq!(target.look(Place::Database, &user).unwrap_err(), refused);
        assert_eq!(target.load(Place::Database, 9, &user), Err(refused));
        assert_eq!(target.delete(Place::Database, &user), Err(refused));
        assert_eq!(target.list(Folder::OfDatabase, &user).unwrap_err(), refused);
        assert_eq!(server.connections(), 2);
        assert_eq!(authorizations(&server).iter().flatten().count(), 1);
    }
}

/// The same if the login is refused later, for example because the password was
/// changed in the meantime.
#[test]
fn a_login_can_be_refused_later() {
    let logins = Arc::new(Mutex::new(0));
    let server = Server::answering(move |request| {
        if request.header("Authorization").is_none() {
            return Answer::new(401).with("WWW-Authenticate", "Basic");
        }
        let mut logins = logins.lock().unwrap();
        *logins += 1;
        Answer::new(if *logins == 1 { 200 } else { 401 }).content("1")
    });
    let mut target = server.target_for(login());
    let user = User::new();
    assert!(target.load(Place::Database, 9, &user).is_ok());
    for _ in 0..2 {
        let result = target.load(Place::Database, 9, &user);
        assert_eq!(result, Err(TargetError::SignInRefused));
    }
    assert_eq!(server.connections(), 3);
}

/// Without a login the answer is the same, and nothing is made up.
#[test]
fn a_server_that_wants_a_login_and_gets_none() {
    let server = Server::answering(|_| Answer::new(401).with("WWW-Authenticate", "Basic"));
    let mut target = server.target();
    let result = target.load(Place::Database, 9, &User::new());
    assert_eq!(result, Err(TargetError::SignInRefused));
    assert_eq!(authorizations(&server), [None]);
}

/// Some servers do not say that they want a login. The user has entered one, so
/// it is used.
#[test]
fn a_server_that_does_not_ask() {
    for status in [207, 403, 404, 405, 400] {
        let server = Server::answering(move |request| match request.header("Authorization") {
            None => Answer::new(status),
            Some(BASIC) => Answer::new(200).content("1"),
            Some(other) => panic!("{other}"),
        });
        let mut target = server.target_for(login());
        assert!(target.load(Place::Database, 9, &User::new()).is_ok());
        assert_eq!(server.connections(), 2, "{status}");
    }
}

/// A page to sign in to a wireless network, a redirection and a server that has
/// other methods: none of them gets the password.
#[test]
fn nobody_else_gets_the_password() {
    for (answer, expected) in [
        (Answer::new(200).content("<html>"), TargetError::Refused),
        (
            Answer::new(302).with("Location", "http://127.0.0.1/"),
            TargetError::Refused,
        ),
        (
            Answer::new(401).with("WWW-Authenticate", "Negotiate"),
            TargetError::Refused,
        ),
        (Answer::new(401), TargetError::Refused),
        (Answer::new(500), TargetError::Refused),
        (Answer::new(503), TargetError::NotReachable),
        (Answer::new(429), TargetError::Busy(Duration::ZERO)),
    ] {
        let text = format!("{answer:?}");
        let server = Server::answering(move |_| answer.clone());
        let mut target = server.target_for(login());
        let user = User::new();
        // Nothing was changed, whatever the answer to the question was.
        let write = target.write(Place::Database, b"1", Condition::IfMissing, &user);
        assert_eq!(write, Err(expected), "{text}");
        assert_eq!(authorizations(&server), [None], "{text}");
    }
}

/// A target for which the user has not agreed that the password can be read on the
/// way.
fn careful(server: &Server) -> WebDav {
    let route = server.route(Trust::Authorities);
    WebDav::new(vec![route], Some(login())).unwrap()
}

/// The user has not agreed to it, so the server gets no login at all (NET-11).
#[test]
fn without_encryption_the_password_needs_the_consent_of_the_user() {
    let user = User::new();
    let basic = "Basic realm=\"NAS\"";
    let digest = "Digest realm=\"NAS\", nonce=\"1\"";
    for (offers, wants_password) in [
        (&[basic][..], true),
        (&[digest, basic], false),
        // It lets strangers in, or it does not say how to sign in.
        (&[], true),
    ] {
        let answer = offers.iter().fold(Answer::new(401), |answer, offer| {
            answer.with("WWW-Authenticate", *offer)
        });
        let answer = if offers.is_empty() {
            Answer::new(404)
        } else {
            answer
        };
        let server = Server::answering(move |_| answer.clone());
        let address = server.address(PATH);
        let wants = wants_readable_password(&address, Patience::default(), &user);
        assert_eq!(wants, Ok(wants_password), "{offers:?}");
        if wants_password {
            let look = careful(&server).look(Place::Database, &user);
            assert_eq!(look.err(), Some(TargetError::Unprotected));
            assert_eq!(authorizations(&server), [None, None], "{offers:?}");
        }
    }
    let own = nas();
    let encrypted = Server::new(Some(own.server(Version::Tls13)), move |visit| {
        let _ = visit.request();
        Answer::new(401)
            .with("WWW-Authenticate", basic)
            .send(&mut *visit.stream);
    });
    let mut target = WebDav::new(vec![encrypted.route(own.trust())], Some(login())).unwrap();
    let look = target.look(Place::Database, &user);
    assert_eq!(look.err(), Some(TargetError::SignInRefused));
    assert_eq!(authorizations(&encrypted), [None, Some(BASIC.to_owned())]);
}

/// At the setup a proof was enough. Whoever is on the way could ask for the
/// password itself later, also in the middle of a sync.
#[test]
fn a_server_cannot_ask_for_more_than_at_the_setup() {
    let user = User::new();
    let guard = Guard::new();
    let disk = Disk::new(Quirks::default());
    disk.lock().unwrap().put("a b.kdbx", b"1");
    let asked = AtomicUsize::new(0);
    let server = Server::answering(move |request| match request.header("Authorization") {
        Some(login) if login.starts_with("Digest ") => {
            assert!(guard.allows(request, PASSWORD));
            disk.lock().unwrap().answer(request)
        }
        Some(_) => panic!("the password has arrived"),
        None if asked.fetch_add(1, Ordering::SeqCst) < 1 => guard.challenge(),
        None => Answer::new(401).with("WWW-Authenticate", "Basic realm=\"NAS\""),
    });
    let mut target = careful(&server);
    assert!(target.look(Place::Database, &user).unwrap().is_some());
    let error = target.load(Place::Database, 9, &user);
    assert_eq!(error, Err(TargetError::Unprotected));
}

/// "Later" is no "no" (NET-18).
#[test]
fn a_busy_server_is_asked_later() {
    let user = User::new();
    let busy = |seconds| Err(TargetError::Busy(Duration::from_secs(seconds)));
    let now = ("Date", "Sun, 06 Nov 1994 08:49:37 GMT");
    for (status, headers, seconds) in [
        (429, &[][..], 0),
        (423, &[], 0),
        (429, &[("Retry-After", "120")], 120),
        (423, &[("Retry-After", " 7 ")], 7),
        (429, &[("Retry-After", "soon")], 0),
        (429, &[("Retry-After", "-5")], 0),
        // Nobody sends us away for days.
        (429, &[("Retry-After", "99999999")], 3600),
        (
            429,
            &[now, ("Retry-After", "Sun, 06 Nov 1994 08:50:37 GMT")],
            60,
        ),
        (
            429,
            &[now, ("Retry-After", "Sun, 06 Nov 1994 08:48:37 GMT")],
            0,
        ),
        (429, &[("Retry-After", "Sun, 06 Nov 1994 08:48:37 GMT")], 0),
    ] {
        let answer = headers
            .iter()
            .fold(Answer::new(status), |it, (name, value)| {
                it.with(name, *value)
            });
        // Once it is busy at once, and once after the login.
        for is_late in [false, true] {
            let answer = answer.clone();
            let server = Server::answering(move |request| {
                if is_late && request.header("Authorization").is_none() {
                    return Answer::new(401).with("WWW-Authenticate", "Basic realm=\"NAS\"");
                }
                answer.clone()
            });
            let mut target = server.target_for(login());
            let look = target.look(Place::Database, &user);
            assert_eq!(look.map(|_| ()), busy(seconds), "{status} {headers:?}");
            let new = Place::Beside("new");
            let written = target.write(new, b"1", Condition::IfMissing, &user);
            assert_eq!(written, busy(seconds), "{status} {headers:?}");
            let place = (new, Place::Database);
            let renamed = target.rename(place.0, place.1, Existing::Replace, &user);
            assert_eq!(renamed, busy(seconds), "{status} {headers:?}");
        }
    }
}
