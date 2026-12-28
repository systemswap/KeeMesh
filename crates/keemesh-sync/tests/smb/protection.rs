//! How a connection is protected (NET-20, NET-21, NET-22).

use std::{
    io::{Read, Write},
    net::TcpListener,
    thread,
};

use keemesh_sync::{
    setup::Patience,
    smb::{Address, Login, Protection, Smb, protection_of},
    target::{Place, Target, TargetError},
};
use smb2::types::{Command, Dialect};

use crate::{
    calls::{ALL, Call, make, prepare},
    disk::status,
    server::{Act, PASSWORD, Server, Settings, login},
    support::control::User,
};

const OLD: [Dialect; 2] = [Dialect::Smb2_0_2, Dialect::Smb2_1];
const CURRENT: [Dialect; 3] = [Dialect::Smb3_0, Dialect::Smb3_0_2, Dialect::Smb3_1_1];

fn settings(dialect: Dialect, encrypts: bool) -> Settings {
    Settings {
        dialect,
        encrypts,
        ..Settings::default()
    }
}

/// Nothing goes out that has to do with the user.
#[test]
fn an_old_version_ends_before_the_login() {
    for dialect in OLD {
        let server = Server::with(settings(dialect, false), prepare);
        let mut target = server.target();
        for call in ALL {
            let result = make(call, &mut target, &User::new());
            let expected = match call {
                // It has not been set up for that at all.
                Call::Overwrite => TargetError::Refused,
                _ => TargetError::Unprotected,
            };
            assert_eq!(result, Err(expected), "{call:?}");
        }
        let state = server.state();
        assert!(state.commands().iter().all(|it| *it == Command::Negotiate));
        assert!(state.visits.is_empty());
    }
}

/// The server counts it as a fault if a request is neither signed nor encrypted,
/// and if one is only signed although it can encrypt.
#[test]
fn everything_is_signed_and_encrypted_where_it_can_be() {
    let current = CURRENT.map(|dialect| [settings(dialect, true), settings(dialect, false)]);
    let old = OLD.map(|dialect| settings(dialect, false));
    for settings in current.into_iter().flatten().chain(old) {
        for call in ALL {
            let server = Server::with(settings, prepare);
            let target = server.target().with_direct_overwriting();
            let mut target = target.with_old_versions();
            let result = make(call, &mut target, &User::new());
            assert!(result.is_ok(), "{call:?} {settings:?}");
        }
    }
}

/// With these versions the server confirms at the end what was agreed on at the
/// beginning. The newest one has the beginning in its keys.
#[test]
fn somebody_in_between_weakens_the_connection() {
    for dialect in [Dialect::Smb2_1, Dialect::Smb3_0, Dialect::Smb3_0_2] {
        let settings = Settings {
            is_weakened: true,
            ..settings(dialect, false)
        };
        let server = Server::with(settings, prepare);
        let mut target = server.target().with_old_versions();
        let result = make(Call::Look, &mut target, &User::new());
        assert_eq!(result, Err(TargetError::Unprotected), "{dialect:?}");
        assert_eq!(server.count(Command::Create), 0);
    }
}

/// A server that leaves the protection away in an answer is not believed, and
/// neither is somebody in between.
#[test]
fn answers_without_protection() {
    for settings in [
        settings(Dialect::Smb3_1_1, true),
        settings(Dialect::Smb3_1_1, false),
        settings(Dialect::Smb3_0_2, true),
        settings(Dialect::Smb3_0_2, false),
    ] {
        for call in ALL {
            // As many requests as there are.
            for number in 0.. {
                let server = Server::with(settings, prepare);
                let mut target = server.target().with_direct_overwriting();
                make(Call::Look, &mut target, &User::new()).unwrap();
                let before = server.state().seen.len();
                let mut count = 0;
                server.script(move |_, _| {
                    count += 1;
                    if count == number + 1 {
                        Act::DoOpenly
                    } else {
                        Act::Do
                    }
                });
                let result = make(call, &mut target, &User::new());
                let state = server.state();
                let Some(seen) = state.seen.get(before + number) else {
                    result.unwrap();
                    break;
                };
                let about = format!("{call:?} {:?} {settings:?}", seen.command);
                match call.is_unknown_without(seen.command) {
                    None => assert!(result.is_ok(), "{about}"),
                    Some(true) => assert_eq!(result, Err(TargetError::Unknown), "{about}"),
                    Some(false) => assert!(
                        matches!(
                            result,
                            Err(TargetError::Refused | TargetError::NotReachable)
                        ),
                        "{about}: {result:?}"
                    ),
                }
            }
        }
    }
}

/// The last answer of the login says who the server is: only one that knows the
/// password can sign it.
#[test]
fn a_login_without_a_signature() {
    for dialect in CURRENT {
        let server = Server::with(settings(dialect, true), prepare);
        server.nth(Command::SessionSetup, 1, || Act::DoOpenly);
        let result = make(Call::Look, &mut server.target(), &User::new());
        assert!(result.is_err());
        assert_eq!(server.count(Command::TreeConnect), 0, "{dialect:?}");
        assert_eq!(server.state().visits.len(), 1);
    }
}

/// A guest has no key, so nothing would be signed.
#[test]
fn guests_are_not_let_in() {
    let all = CURRENT.map(|dialect| [settings(dialect, true), settings(dialect, false)]);
    for settings in all.into_iter().flatten() {
        for (user, expected) in [
            ("somebody", TargetError::SignInRefused),
            ("Guest", TargetError::Unprotected),
        ] {
            let settings = Settings {
                lets_guests_in: true,
                ..settings
            };
            let server = Server::with(settings, prepare);
            let login = Login::new(user, "secret".to_owned().into()).unwrap();
            let mut target = Smb::new(vec![server.address()], login).unwrap();
            let result = make(Call::Look, &mut target, &User::new());
            assert_eq!(result, Err(expected), "{user} {settings:?}");
            assert_eq!(server.count(Command::TreeConnect), 0);
            assert_eq!(server.state().visits.len(), 1);
        }
    }
}

#[test]
fn what_a_server_can_do_is_known_before_the_login() {
    let patience = Patience::default();
    for (settings, is_current, encrypts) in [
        (settings(Dialect::Smb2_0_2, false), false, false),
        (settings(Dialect::Smb2_1, true), false, false),
        (settings(Dialect::Smb3_0, false), true, false),
        (settings(Dialect::Smb3_0_2, true), true, true),
        (settings(Dialect::Smb3_1_1, false), true, false),
        (settings(Dialect::Smb3_1_1, true), true, true),
    ] {
        let server = Server::new(settings);
        let protection = protection_of(&server.address(), patience, &User::new());
        let expected = Protection {
            is_current,
            encrypts,
        };
        assert_eq!(protection, Ok(expected));
        assert_eq!(server.state().commands(), [Command::Negotiate]);
    }
    let user = User::new();
    user.cancel();
    let server = Server::new(Settings::default());
    let protection = protection_of(&server.address(), patience, &user);
    assert_eq!(protection, Err(TargetError::Cancelled));
    server.once(Command::Negotiate, || Act::Refuse(status::NOT_SUPPORTED));
    let protection = protection_of(&server.address(), patience, &User::new());
    assert_eq!(protection, Err(TargetError::Refused));
}

/// Something else answers, or the first version of the protocol.
#[test]
fn not_a_server_for_this_protocol() {
    let first_version = [
        b"\0\0\0\x27\xFFSMB\x72\0\0\0\0\x98\x01\x28".to_vec(),
        vec![0; 64],
    ];
    for (answer, expected) in [
        (
            b"HTTP/1.1 400 Bad Request\r\n\r\n".to_vec(),
            TargetError::Refused,
        ),
        (b"SSH-2.0-server\r\n".to_vec(), TargetError::Refused),
        (first_version.concat(), TargetError::Refused),
        (vec![0; 200], TargetError::Refused),
        (vec![], TargetError::NotReachable),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = listener.local_addr().unwrap().to_string();
        let about = String::from_utf8_lossy(&answer).into_owned();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut length = [0; 4];
            stream.read_exact(&mut length).unwrap();
            let length = u32::from_be_bytes(length).try_into().unwrap();
            stream.read_exact(&mut vec![0; length]).unwrap();
            stream.write_all(&answer).unwrap();
            // Whatever comes later must not be a login.
            let mut rest = Vec::new();
            let _ = stream.shutdown(std::net::Shutdown::Write);
            let _ = stream.read_to_end(&mut rest);
            rest
        });
        let address = Address::of_file(&host, "share", "a.kdbx").unwrap();
        let mut target = Smb::new(vec![address], login()).unwrap();
        let result = target.look(Place::Database, &User::new());
        assert_eq!(result.unwrap_err(), expected, "{about}");
        assert_eq!(server.join().unwrap(), [], "{about}");
    }
}

#[test]
fn the_password_is_nowhere_in_the_messages() {
    // It would be in one of these forms.
    let forms = [
        PASSWORD.as_bytes().to_vec(),
        PASSWORD.encode_utf16().flat_map(u16::to_le_bytes).collect(),
    ];
    for dialect in CURRENT {
        let server = Server::with(settings(dialect, false), prepare);
        server.state().keeps_all = true;
        make(Call::Look, &mut server.target(), &User::new()).unwrap();
        let all = std::mem::take(&mut server.state().heard);
        assert!(all.len() > 500);
        for form in &forms {
            assert!(!all.windows(form.len()).any(|part| part == form));
        }
    }
}
