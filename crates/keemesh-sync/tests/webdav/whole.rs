//! The whole procedure of a sync over HTTP, with real databases of several devices
//! (SYNC-26, SYNC-29b, SYNC-33).

use std::{
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use keemesh_sync::{
    status::{Problem, Status},
    target::{Target, TargetError},
    tls::Trust,
    webdav::{Address, Login, Route, WebDav},
};

use crate::{
    certificates::nas,
    disk::{Disk, Quirks, Versions, serve},
    server::{PATH, Server},
    support::{
        breaks::{self, Site},
        certificate::Version,
        control::User,
        device::{Device, empty, titles_in},
        http::Answer,
    },
};

const DATABASE: &str = "a b.kdbx";
const BASIC: &str = "Basic c29tZWJvZHk6c2VjcmV0";

/// A server that wants to know who is there, and whose clock goes on as it does for
/// the user.
///
/// If it keeps halves, it writes a file while it arrives, and keeps the half of it if
/// the connection ends.
struct Place {
    server: Server,
    disk: Arc<Mutex<Disk>>,
    trust: Trust,
    kind: Kind,
    refuses: Arc<AtomicBool>,
    /// The ports of the clients.
    refused: Arc<Mutex<Vec<u16>>>,
}

/// What the server does, and what the devices make of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// It checks versions and keeps no halves.
    Strict,
    /// It checks no versions and keeps halves.
    Simple,
    /// It checks versions and keeps halves. The devices know it.
    Halving,
    /// The same, but the devices write in place all the same, because the server would
    /// lose something else with a new file.
    HalvingInPlace,
}

impl Kind {
    fn keeps_halves(self) -> bool {
        self != Self::Strict
    }
}

impl Place {
    fn site(user: &User, is_encrypted: bool, kind: Kind) -> Box<dyn Site> {
        let disk = Disk::new(Quirks {
            versions: if kind == Kind::Simple {
                Versions::None
            } else {
                Versions::Strong
            },
            ..Quirks::default()
        });
        disk.lock().unwrap().clock = Some(user.clone());
        let refuses = Arc::new(AtomicBool::new(false));
        let refused = Arc::new(Mutex::new(Vec::new()));
        let identity = is_encrypted.then(nas);
        let encryption = identity.as_ref().map(|it| it.server(Version::Tls13));
        let shared = (
            Arc::clone(&disk),
            Arc::clone(&refuses),
            Arc::clone(&refused),
        );
        let server = Server::new(encryption, move |visit| {
            let arrived = visit.arrived_at(kind.keeps_halves());
            let Some((request, _)) = arrived else {
                return;
            };
            let (disk, refuses, refused) = &shared;
            let header = request.header("Authorization");
            assert!(header.is_none_or(|header| header == BASIC));
            let is_right = header.is_some() && !refuses.load(Ordering::SeqCst);
            let answer = if is_right {
                disk.lock().unwrap().answer(&request)
            } else {
                if header.is_some() {
                    refused.lock().unwrap().push(visit.port);
                }
                Answer::new(401).with("WWW-Authenticate", "Basic realm=\"x\"")
            };
            answer.send(&mut *visit.stream);
        });
        let trust = identity.map_or(Trust::Authorities, |identity| identity.trust());
        Box::new(Self {
            server,
            disk,
            trust,
            kind,
            refuses,
            refused,
        })
    }

    fn with_versions(user: &User) -> Box<dyn Site> {
        Self::site(user, false, Kind::Strict)
    }

    fn without_versions(user: &User) -> Box<dyn Site> {
        Self::site(user, false, Kind::Simple)
    }

    fn with_halves(user: &User) -> Box<dyn Site> {
        Self::site(user, false, Kind::Halving)
    }

    fn with_halves_in_place(user: &User) -> Box<dyn Site> {
        Self::site(user, false, Kind::HalvingInPlace)
    }

    fn encrypted(user: &User) -> Box<dyn Site> {
        Self::site(user, true, Kind::Strict)
    }

    fn encrypted_without_versions(user: &User) -> Box<dyn Site> {
        Self::site(user, true, Kind::Simple)
    }
}

impl Site for Place {
    fn server(&self) -> SocketAddr {
        ([127, 0, 0, 1], self.server.port()).into()
    }

    fn target(&self, through: SocketAddr) -> Box<dyn Target + Send> {
        let scheme = match self.trust {
            Trust::Authorities => "http",
            Trust::Exactly(_) => "https",
        };
        let route = Route {
            address: Address::of_file(&format!("{scheme}://{through}"), PATH).unwrap(),
            trust: self.trust,
            checks_versions: self.kind != Kind::Simple,
            writes_in_place: matches!(self.kind, Kind::Strict | Kind::HalvingInPlace),
        };
        let login = Login::new("somebody".to_owned(), "secret".to_owned().into());
        let target = WebDav::new(vec![route], login).unwrap();
        Box::new(target.with_readable_password())
    }

    fn checks_versions(&self) -> bool {
        matches!(self.kind, Kind::Strict | Kind::HalvingInPlace)
    }

    fn can_be_half(&self) -> bool {
        self.kind == Kind::HalvingInPlace
    }

    fn database(&self) -> Option<Vec<u8>> {
        self.disk.lock().unwrap().get(DATABASE).map(<[u8]>::to_vec)
    }

    fn names(&self) -> Vec<String> {
        let disk = self.disk.lock().unwrap();
        disk.names().into_iter().map(str::to_owned).collect()
    }

    /// HTTP knows no sessions.
    fn forget_everybody(&self) {}

    fn refuse_logins(&self, refuses: bool) {
        self.refuses.store(refuses, Ordering::SeqCst);
    }

    fn refused_logins(&self) -> Vec<u16> {
        self.refused.lock().unwrap().clone()
    }
}

#[test]
fn a_sync_that_breaks_at_every_place() {
    breaks::at_every_place(Place::with_versions);
}

#[test]
fn a_sync_without_versions_that_breaks_at_every_place() {
    breaks::at_every_place(Place::without_versions);
}

/// A server that checks versions can still keep the half of a file. If that is known,
/// the database never is one.
#[test]
fn a_sync_that_breaks_at_every_place_of_a_server_with_halves() {
    breaks::at_every_place(Place::with_halves);
}

/// If such a server is written in place all the same, the database can be half for a
/// while. The device that has sent it puts it right, and nobody is asked.
#[test]
fn a_sync_in_place_that_breaks_at_every_place_of_a_server_with_halves() {
    breaks::at_every_place(Place::with_halves_in_place);
}

#[test]
fn an_encrypted_sync_that_breaks_at_every_place() {
    breaks::at_every_place(Place::encrypted);
}

#[test]
fn connections_that_break_at_random() {
    breaks::at_random(&[
        Place::with_versions,
        Place::without_versions,
        Place::with_halves,
        Place::with_halves_in_place,
        Place::encrypted,
        Place::encrypted_without_versions,
    ]);
}

/// Some servers take only files of the kinds that they know. The temporary file has
/// the extension of the database as well (SYNC-26).
#[test]
fn a_server_that_takes_only_databases() {
    let disk = Disk::new(Quirks {
        versions: Versions::None,
        demands_extension: true,
        ..Quirks::default()
    });
    let server = serve(&disk);
    let target = || crate::server::target(vec![server.route(Trust::Authorities)], None);
    let user = User::new();
    let mut one = Device::new(empty());
    let mut other = one.other();
    one.enter("from the first device");
    other.enter("from the second device");
    assert_eq!(one.sync(&mut target(), &user), (Status::Synced, true));
    assert_eq!(other.sync(&mut target(), &user), (Status::Synced, true));
    let disk = disk.lock().unwrap();
    assert_eq!(disk.names(), [DATABASE]);
    assert_eq!(titles_in(disk.get(DATABASE).unwrap()), other.titles());
}

/// The database is never removed to make room for the new one (SYNC-26b). If a
/// server neither checks versions nor lets a file take the place of another one,
/// the user is told so, and the old version stays.
#[test]
fn a_server_that_never_replaces_a_file() {
    for has_no_move in [false, true] {
        for checks_versions in [false, true] {
            let disk = Disk::new(Quirks {
                never_replaces: true,
                has_no_move,
                ..Quirks::default()
            });
            let server = serve(&disk);
            let mut route = server.route(Trust::Authorities);
            route.checks_versions = true;
            let target = |route: &Route| crate::server::target(vec![route.clone()], None);
            let user = User::new();
            let mut one = Device::new(empty());
            let mut other = one.other();
            one.enter("from the first device");
            assert_eq!(one.sync(&mut target(&route), &user).0, Status::Synced);
            let before = disk.lock().unwrap().get(DATABASE).unwrap().to_vec();

            route.checks_versions = checks_versions;
            other.enter("from the second device");
            let (status, _) = other.sync(&mut target(&route), &user);
            let disk = disk.lock().unwrap();
            assert_eq!(disk.names(), [DATABASE]);
            let now = disk.get(DATABASE).unwrap();
            if checks_versions {
                assert_eq!(status, Status::Synced);
                assert_eq!(titles_in(now), other.titles());
            } else {
                let expected = Problem::Target(TargetError::CannotRename);
                assert_eq!(status, Status::Failed(expected));
                assert_eq!(now, before);
            }
        }
    }
}

#[test]
#[ignore = "asks the name service of the system"]
fn a_name_that_nobody_knows() {
    for scheme in ["http", "https"] {
        let route = Route {
            address: Address::of_file(&format!("{scheme}://nobody.invalid"), PATH).unwrap(),
            trust: Trust::Authorities,
            checks_versions: true,
            writes_in_place: true,
        };
        breaks::without_a_name(&mut crate::server::target(vec![route], None));
    }
}
