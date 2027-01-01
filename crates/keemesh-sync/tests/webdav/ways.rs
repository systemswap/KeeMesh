//! Several addresses for one target (NET-03).

use std::io::Write as _;

use keemesh_sync::{
    setup::SetupProblem,
    target::{Condition, Place, Target, TargetError},
    tls::Trust,
    webdav::{Address, Login, Route, WebDav},
};

use crate::{
    certificates::nas,
    server::{Server, target},
    support::{certificate::Version, control::User, http::Answer, nowhere::Nowhere},
};

fn answering(content: &'static str) -> Server {
    Server::answering(move |_| Answer::new(200).content(content))
}

/// A way to an address at which nobody is.
fn to_nowhere(nowhere: &Nowhere, scheme: &str, trust: Trust) -> Route {
    let address = format!("{scheme}://{}/x/a%20b.kdbx", nowhere.address());
    Route {
        address: Address::parse(&address).unwrap(),
        trust,
        checks_versions: false,
        writes_in_place: true,
    }
}

#[test]
fn the_first_address_that_works_is_used() {
    let (home, outside) = (answering("home"), answering("outside"));
    let routes = vec![
        home.route(Trust::Authorities),
        outside.route(Trust::Authorities),
    ];
    let user = User::new();
    let mut both = target(routes.clone(), None);
    assert_eq!(both.load(Place::Database, 9, &user).unwrap(), b"home");
    assert_eq!(outside.connections(), 0);

    // Not at home. What can be done depends on the way that is used.
    let nowhere = Nowhere::new();
    let first = to_nowhere(&nowhere, "http", Trust::Authorities);
    let mut routes = vec![first, routes[1].clone()];
    routes[1].checks_versions = true;
    let mut target = target(routes, None);
    assert!(!target.capabilities().checks_versions);
    assert_eq!(target.load(Place::Database, 9, &user).unwrap(), b"outside");
    assert!(target.capabilities().checks_versions);
}

/// Away from home nothing comes back from the first address. The second one does
/// not have to wait for that as long as a server may take that has to wake up.
#[cfg(target_os = "linux")]
#[test]
fn a_silent_address_does_not_hold_up_the_others() {
    use std::time::Duration;

    let silence = crate::support::nowhere::Silence::new();
    let address = format!("http://{}/x/a.kdbx", silence.address());
    let first = Route {
        address: Address::parse(&address).unwrap(),
        trust: Trust::Authorities,
        checks_versions: false,
        writes_in_place: true,
    };
    let outside = answering("outside");
    let mut second = outside.route(Trust::Authorities);
    second.address = outside.address("/my folder/a.kdbx");
    let mut target = target(vec![first.clone(), second], None);
    let user = User::new();
    let second = Duration::from_secs(1);
    let waited = std::thread::scope(|scope| {
        let load = scope.spawn(|| target.load(Place::Database, 9, &user));
        let mut waited = Duration::ZERO;
        while !load.is_finished() {
            std::thread::sleep(Duration::from_millis(150));
            if outside.connections() == 0 {
                user.wait(second);
                waited += second;
            }
        }
        assert_eq!(load.join().unwrap().unwrap(), b"outside");
        waited
    });
    assert!((3 * second..10 * second).contains(&waited), "{waited:?}");
}

/// Once something was sent, the other address could be another server. It is not
/// used, even if the first one does not answer any more.
#[test]
fn the_address_does_not_change_in_the_middle() {
    let home = Server::new(None, |visit| {
        visit.request();
        if visit.number == 0 {
            Answer::new(200).content("home").send(&mut *visit.stream);
        }
    });
    let outside = answering("outside");
    let routes = vec![
        home.route(Trust::Authorities),
        outside.route(Trust::Authorities),
    ];
    let mut target = target(routes, None);
    let user = User::new();
    assert_eq!(target.load(Place::Database, 9, &user).unwrap(), b"home");
    // It takes requests and says nothing more.
    let load = target.load(Place::Database, 9, &user);
    assert_eq!(load, Err(TargetError::NotReachable));
    let mut write = || target.write(Place::Database, b"1", Condition::IfMissing, &user);
    assert_eq!(write(), Err(TargetError::Unknown));
    // It is gone.
    let _nowhere = home.end();
    assert_eq!(write(), Err(TargetError::NotReachable));
    assert_eq!(outside.connections(), 0);
}

/// In another network the address of the server at home can belong to somebody
/// else. That one gets nothing, and the next address is used.
#[test]
fn a_wrong_certificate_is_not_the_end() {
    let (own, foreign) = (nas(), nas());
    let encrypted = |identity: &crate::support::certificate::Identity| {
        Server::new(Some(identity.server(Version::Tls13)), |visit| {
            if visit.request().is_some() {
                Answer::new(200).content("1").send(&mut *visit.stream);
            }
        })
    };
    let (stranger, outside) = (encrypted(&foreign), encrypted(&own));
    let user = User::new();
    let routes = vec![stranger.route(own.trust()), outside.route(own.trust())];
    let mut target = target(routes, None);
    assert_eq!(target.load(Place::Database, 9, &user).unwrap(), b"1");
    assert!(stranger.requests().is_empty());

    // If nothing else works, the user has to know about the certificate, and not
    // only that nobody is there (NET-14).
    let nobody = Nowhere::new();
    let nobody = to_nowhere(&nobody, "https", own.trust());
    for routes in [
        vec![stranger.route(own.trust()), nobody.clone()],
        vec![nobody, stranger.route(own.trust())],
    ] {
        let mut target = crate::server::target(routes, None);
        let load = target.load(Place::Database, 9, &user);
        assert_eq!(load, Err(TargetError::Certificate));
    }
}

/// Addresses with and without encryption never belong to one target. Whoever blocks
/// the encrypted one, or answers in its place, would be told the password through
/// the other one.
#[test]
fn encryption_is_never_given_up() {
    let own = nas();
    let blocked = Server::new(Some(own.server(Version::Tls13)), |_| {});
    let open = answering("1");
    let encrypted = blocked.route(own.trust());
    let plain = open.route(Trust::Authorities);
    for routes in [
        vec![encrypted.clone(), plain.clone()],
        vec![plain.clone(), encrypted.clone()],
        vec![encrypted.clone(), encrypted, plain],
    ] {
        let login = Login::new("somebody".to_owned(), "secret".to_owned().into());
        let problem = WebDav::new(routes, login).err();
        assert_eq!(problem, Some(SetupProblem::MixedEncryption));
    }
    assert_eq!(blocked.connections() + open.connections(), 0);
}

/// Something that does not speak TLS is not the server either.
#[test]
fn a_server_without_encryption_is_not_the_end() {
    let own = nas();
    let babbler = Server::new(None, |visit| {
        let _ = visit.stream.write_all(b"this is not encrypted\r\n");
        visit.request();
    });
    let mut wrong = babbler.route(own.trust());
    let address = format!("https://127.0.0.1:{}/x/a%20b.kdbx", babbler.port());
    wrong.address = Address::parse(&address).unwrap();
    let outside = Server::new(Some(own.server(Version::Tls13)), |visit| {
        if visit.request().is_some() {
            Answer::new(200).content("1").send(&mut *visit.stream);
        }
    });
    let user = User::new();
    let mut only = target(vec![wrong.clone()], None);
    let load = only.load(Place::Database, 9, &user);
    assert_eq!(load, Err(TargetError::Refused));
    let mut both = target(vec![wrong, outside.route(own.trust())], None);
    assert_eq!(both.load(Place::Database, 9, &user).unwrap(), b"1");
    assert!(babbler.requests().is_empty());
}

/// Each address has its own path, and the new name of a file follows the one that
/// is used.
#[test]
fn every_address_has_its_own_path() {
    let server = answering("");
    let mut route = server.route(Trust::Authorities);
    route.address = server.address("/remote/dav/a b.kdbx");
    let nowhere = Nowhere::new();
    let first = to_nowhere(&nowhere, "http", Trust::Authorities);
    let mut target = target(vec![first, route], None);
    let (from, to) = (Place::Beside("ä"), Place::Database);
    let existing = keemesh_sync::target::Existing::Replace;
    target.rename(from, to, existing, &User::new()).unwrap();
    let request = server.requests().pop().unwrap();
    assert_eq!(request.path, "/remote/dav/%C3%A4");
    let expected = format!("http://127.0.0.1:{}/remote/dav/a%20b.kdbx", server.port());
    assert_eq!(request.header("Destination"), Some(expected.as_str()));
}

/// The name of a computer is looked up. The one of this computer is known
/// without asking anybody.
#[test]
fn a_name_instead_of_a_number() {
    let server = answering("1");
    let mut route = server.route(Trust::Authorities);
    let address = format!("http://localhost:{}/a%20b.kdbx", server.port());
    route.address = Address::parse(&address).unwrap();
    let mut target = target(vec![route], None);
    let load = target.load(Place::Database, 9, &User::new());
    assert_eq!(load.unwrap(), b"1");
    let request = server.requests().pop().unwrap();
    let host = format!("localhost:{}", server.port());
    assert_eq!(request.header("Host"), Some(host.as_str()));
}
