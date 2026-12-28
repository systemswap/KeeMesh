//! Which servers are trusted, and that nobody else gets the login (NET-12 to
//! NET-14).

use std::{
    io::{Read, Write},
    process::Command,
    sync::{Arc, Mutex},
    time::Duration,
};

use keemesh_sync::{
    setup::Patience,
    target::{Condition, Place, Target, TargetError},
    tls::{Certificate, CertificateFingerprint, Trust},
    webdav::{Login, WebDav, certificate_of},
};
use sha2::Digest as _;

use crate::{
    server::{PATH, Server, target},
    support::{
        certificate::{Identity, Text, Version},
        control::User,
        http::Answer,
    },
};

/// The clock stands still, so this never ends if no test wants it.
const PATIENCE: Patience = Patience {
    connect: Duration::from_secs(3),
    silence: Duration::from_secs(30),
};

const VERSIONS: [Version; 2] = [Version::Tls12, Version::Tls13];

/// A certificate that a server at home has made itself.
pub(crate) fn nas() -> Identity {
    Identity::alone(&Text::default())
}

impl Identity {
    /// Computed here and not by the code that is tested.
    pub(crate) fn fingerprint(&self) -> CertificateFingerprint {
        let sum = sha2::Sha256::digest(&self.certificate);
        let text: String = sum.iter().map(|byte| format!("{byte:02x}")).collect();
        CertificateFingerprint::parse(&text).unwrap()
    }

    pub(crate) fn trust(&self) -> Trust {
        Trust::Exactly(self.fingerprint())
    }
}

/// A server that remembers every byte that arrives behind the encryption.
fn curious(identity: &Identity, version: Version) -> (Server, Arc<Mutex<Vec<u8>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let all = Arc::clone(&seen);
    let server = Server::new(Some(identity.server(version)), move |visit| {
        let mut byte = [0];
        let mut head = Vec::new();
        while visit.stream.read(&mut byte).is_ok_and(|count| count > 0) {
            all.lock().unwrap().push(byte[0]);
            head.push(byte[0]);
            if head.ends_with(b"\r\n\r\n") {
                let is_signed = head.windows(14).any(|it| it == b"authorization:");
                let answer = if is_signed {
                    Answer::new(200).content("1")
                } else {
                    Answer::new(401).with("WWW-Authenticate", "Basic")
                };
                answer.send(&mut *visit.stream);
                break;
            }
        }
    });
    (server, seen)
}

fn load(server: &Server, trust: Trust) -> Result<Vec<u8>, TargetError> {
    let login = Login::new("somebody".to_owned(), "secret".to_owned().into());
    let mut target = target(vec![server.route(trust)], login);
    target.load(Place::Database, 9, &User::new())
}

#[test]
fn the_confirmed_certificate_is_accepted() {
    for version in VERSIONS {
        let identity = nas();
        let (server, seen) = curious(&identity, version);
        assert_eq!(load(&server, identity.trust()), Ok(b"1".to_vec()));
        assert!(!seen.lock().unwrap().is_empty());
    }
}

/// The name, the time and the issuer say nothing if it is exactly this
/// certificate (NET-13).
#[test]
fn a_confirmed_certificate_can_be_old_and_for_another_name() {
    let identity = Identity::alone(&Text {
        days: (-900, -500),
        addresses: vec![[10, 0, 0, 1].into()],
        ..Text::default()
    });
    let (server, _) = curious(&identity, Version::Tls13);
    assert_eq!(load(&server, identity.trust()), Ok(b"1".to_vec()));
}

/// Not one byte arrives at a server with another certificate, neither the login
/// nor the name of the file.
#[test]
fn another_certificate_gets_nothing() {
    for version in VERSIONS {
        let confirmed = nas();
        let others = [
            // Somebody else with the same text.
            nas(),
            // The certificate was renewed for the same key. The user is asked
            // again (NET-14).
            confirmed.renewed(&Text {
                serial: 2,
                ..Text::default()
            }),
            // The right certificate without the key for it (NET-13a).
            confirmed.with_key_of(&nas()),
        ];
        for (number, other) in others.iter().enumerate() {
            let (server, seen) = curious(other, version);
            let result = load(&server, confirmed.trust());
            assert_eq!(
                result,
                Err(TargetError::Certificate),
                "{number} {version:?}"
            );
            assert_eq!(server.connections(), 1);
            let seen = seen.lock().unwrap();
            assert!(
                seen.is_empty(),
                "{number}: {}",
                String::from_utf8_lossy(&seen)
            );
        }
    }
}

/// The same between two calls to one target: every connection is checked.
#[test]
fn a_certificate_that_changes_in_the_meantime() {
    let (first, second) = (nas(), nas());
    let configs = [&first, &second].map(|it| it.server(Version::Tls13));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let requests = Arc::clone(&seen);
    let server = Server::new(None, move |visit| {
        // The encryption is done here, because it is not always the same.
        let config = &configs[visit.number.min(1)];
        let mut connection = rustls::ServerConnection::new(Arc::clone(config)).unwrap();
        let mut stream = rustls::Stream::new(&mut connection, &mut visit.stream);
        let mut buffer = vec![0; 4096];
        if let Ok(count) = stream.read(&mut buffer) {
            requests.lock().unwrap().push(buffer[..count].to_vec());
            let _ = stream.write_all(&Answer::new(200).content("1").bytes());
        }
    });
    let mut route = server.route(first.trust());
    let address = format!("https://127.0.0.1:{}", server.port());
    route.address = keemesh_sync::webdav::Address::of_file(&address, PATH).unwrap();
    let mut target = target(vec![route], None);
    let user = User::new();
    assert_eq!(target.load(Place::Database, 9, &user), Ok(b"1".to_vec()));
    let write = target.write(Place::Database, b"new", Condition::IfMissing, &user);
    assert_eq!(write, Err(TargetError::Certificate));
    assert_eq!(seen.lock().unwrap().len(), 1);
}

/// A session that is resumed shows no certificate. The server offers that, but
/// every connection starts from the beginning.
#[test]
fn every_connection_shows_the_certificate_again() {
    for version in VERSIONS {
        let own = nas();
        let config = own.server(version);
        let starts = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&starts);
        let server = Server::new(None, move |visit| {
            let mut connection = rustls::ServerConnection::new(Arc::clone(&config)).unwrap();
            let mut stream = rustls::Stream::new(&mut connection, &mut visit.stream);
            let _ = stream.read(&mut [0; 4096]);
            seen.lock().unwrap().push(stream.conn.handshake_kind());
            let _ = stream.write_all(&Answer::new(200).content("1").bytes());
        });
        let mut route = server.route(own.trust());
        let address = format!("https://127.0.0.1:{}", server.port());
        route.address = keemesh_sync::webdav::Address::of_file(&address, PATH).unwrap();
        let mut target = target(vec![route], None);
        for _ in 0..3 {
            let load = target.load(Place::Database, 9, &User::new());
            assert_eq!(load, Ok(b"1".to_vec()));
        }
        let full = Some(rustls::HandshakeKind::Full);
        assert_eq!(*starts.lock().unwrap(), [full; 3], "{version:?}");
    }
}

/// The normal check with the authorities of the system: none of them has issued
/// such a certificate (NET-12).
#[test]
fn an_unknown_issuer_is_not_trusted() {
    for version in VERSIONS {
        let (server, seen) = curious(&nas(), version);
        assert_eq!(
            load(&server, Trust::Authorities),
            Err(TargetError::Certificate)
        );
        assert!(seen.lock().unwrap().is_empty());
    }
}

/// The variable names a file with the authorities. It is read by the program
/// itself, so a second one is started for this test.
const AUTHORITIES: &str = "SSL_CERT_FILE";
const IS_CHILD: &str = "KEEMESH_TEST_IS_CHILD";

/// The normal check with an authority that the system trusts: the name and the
/// time count now.
#[cfg(target_os = "linux")]
#[test]
fn the_normal_check() {
    if std::env::var_os(IS_CHILD).is_none() {
        let folder = std::env::temp_dir().join(format!("keemesh-authority-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        // The second program makes the authority and puts it there before it
        // connects for the first time.
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "certificates::the_normal_check"])
            .env(AUTHORITIES, folder.join("authority.pem"))
            .env("SSL_CERT_DIR", &folder)
            .env(IS_CHILD, "1")
            .output()
            .unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{text}");
        assert!(text.contains("1 passed"), "{text}");
        return;
    }
    let own = Text {
        name: "authority",
        is_authority: true,
        ..Text::default()
    };
    let authority = Identity::alone(&own);
    std::fs::write(std::env::var_os(AUTHORITIES).unwrap(), authority.pem()).unwrap();

    let localhost = Text::default();
    for (text, is_right) in [
        (localhost.clone(), true),
        (
            Text {
                addresses: vec![[10, 0, 0, 1].into()],
                ..localhost.clone()
            },
            false,
        ),
        (
            Text {
                days: (-20, -10),
                ..localhost.clone()
            },
            false,
        ),
        (
            Text {
                days: (10, 20),
                ..localhost.clone()
            },
            false,
        ),
    ] {
        for version in VERSIONS {
            let identity = authority.issue(&own, &text);
            let (server, seen) = curious(&identity, version);
            let expected = if is_right {
                Ok(b"1".to_vec())
            } else {
                Err(TargetError::Certificate)
            };
            assert_eq!(load(&server, Trust::Authorities), expected);
            assert_eq!(seen.lock().unwrap().is_empty(), !is_right);
            let shown = certificate_of(&server.address(PATH), PATIENCE, &User::new()).unwrap();
            assert_eq!(shown.is_trusted, is_right);
            // Of a trusted one another key is no more use than of any other.
            let (server, seen) = curious(&identity.with_key_of(&nas()), version);
            let result = load(&server, Trust::Authorities);
            assert_eq!(result, Err(TargetError::Certificate));
            assert!(seen.lock().unwrap().is_empty());
        }
    }
}

/// The dialog of the setup shows what the server has, and the server learns
/// nothing (NET-13).
#[test]
fn the_certificate_is_shown_without_a_login() {
    for version in VERSIONS {
        let identity = Identity::alone(&Text {
            name: "nas.example",
            organisation: "Müsli & Co",
            ..Text::default()
        });
        let (server, seen) = curious(&identity, version);
        let shown = certificate_of(&server.address(PATH), PATIENCE, &User::new()).unwrap();
        let Certificate {
            fingerprint,
            is_trusted,
            owner,
            issuer,
            valid_from,
            valid_until,
        } = shown;
        assert_eq!(fingerprint, identity.fingerprint());
        assert!(!is_trusted);
        assert_eq!(owner.name.as_deref(), Some("nas.example"));
        assert_eq!(owner.organisation.as_deref(), Some("Müsli & Co"));
        assert_eq!(issuer, owner);
        let days = valid_until.unwrap().since(valid_from.unwrap()).unwrap();
        assert_eq!(days.as_secs(), 366 * 24 * 60 * 60);
        assert_eq!(server.connections(), 1);
        assert!(seen.lock().unwrap().is_empty());
        // The confirmed certificate is the one that is accepted then.
        let result = load(&server, Trust::Exactly(fingerprint));
        assert_eq!(result, Ok(b"1".to_vec()));
    }
}

/// A certificate without its key is not even offered for confirmation: the user
/// would confirm the one of somebody else.
#[test]
fn a_certificate_without_its_key_is_not_shown() {
    for version in VERSIONS {
        let (server, seen) = curious(&nas().with_key_of(&nas()), version);
        let shown = certificate_of(&server.address(PATH), PATIENCE, &User::new());
        assert_eq!(shown, Err(TargetError::Certificate));
        assert!(seen.lock().unwrap().is_empty());
    }
}

/// An address without encryption, a server without encryption, one that says
/// nothing, and a user who cancels.
#[test]
fn a_certificate_that_cannot_be_shown() {
    let user = User::new();
    let plain = Server::answering(|_| Answer::new(200));
    let shown = certificate_of(&plain.address(PATH), PATIENCE, &user);
    assert_eq!(shown, Err(TargetError::Refused));
    assert_eq!(plain.connections(), 0);

    let encrypted = |server: &Server| {
        let address = format!("https://127.0.0.1:{}", server.port());
        keemesh_sync::webdav::Address::of_file(&address, PATH).unwrap()
    };
    let chatty = Server::new(None, |visit| {
        let _ = visit.stream.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
        let _ = visit.stream.read_to_end(&mut Vec::new());
    });
    let shown = certificate_of(&encrypted(&chatty), PATIENCE, &user);
    assert_eq!(shown, Err(TargetError::Refused));

    let hasty = Server::new(None, |_| {});
    let shown = certificate_of(&encrypted(&hasty), PATIENCE, &user);
    assert_eq!(shown, Err(TargetError::NotReachable));

    let silent = Server::new(None, |visit| {
        let _ = visit.stream.read_to_end(&mut Vec::new());
    });
    let shown = user.hurry(
        || silent.connections() == 1,
        || certificate_of(&encrypted(&silent), PATIENCE, &user),
    );
    assert_eq!(shown, Err(TargetError::NotReachable));
    user.cancel();
    let shown = certificate_of(&encrypted(&silent), PATIENCE, &user);
    assert_eq!(shown, Err(TargetError::Cancelled));
}

/// The promise about sending holds behind the encryption as well.
#[test]
fn an_encrypted_connection_that_ends() {
    for version in VERSIONS {
        let identity = nas();
        let server = Server::new(Some(identity.server(version)), |visit| {
            let _ = visit.stream.read(&mut [0; 10]);
        });
        let mut target: WebDav = target(vec![server.route(identity.trust())], None);
        let user = User::new();
        let write = target.write(Place::Database, b"1", Condition::IfMissing, &user);
        assert_eq!(write, Err(TargetError::Unknown));
        let load = target.load(Place::Database, 9, &user);
        assert_eq!(load, Err(TargetError::NotReachable));
        assert_eq!(server.connections(), 2);

        // The connection ends in the handshake: nothing of the request was sent.
        let server = Server::new(None, |visit| {
            let _ = visit.stream.read(&mut [0; 10]);
        });
        let mut route = server.route(identity.trust());
        let address = format!("https://127.0.0.1:{}", server.port());
        route.address = keemesh_sync::webdav::Address::of_file(&address, PATH).unwrap();
        let mut target = crate::server::target(vec![route], None);
        let write = target.write(Place::Database, b"1", Condition::IfMissing, &user);
        assert_eq!(write, Err(TargetError::NotReachable));
    }
}
