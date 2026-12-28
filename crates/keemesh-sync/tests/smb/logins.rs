//! Signing in, and where (NET-03, NET-24).

use std::{
    io::{Read, Write},
    net::TcpStream,
};

use keemesh_sync::{
    smb::{Address, Login, Smb},
    target::TargetError,
};
use smb2::types::{Command, Dialect};

use crate::{
    calls::{ALL, Call, OLD, make, prepare},
    disk::status,
    server::{Act, NAME, PASSWORD, Server, Settings, USER, Visit, login},
    support::{control::User, nowhere::Nowhere},
};

const LOCKED_OUT: u32 = 0xC000_0234;
const NO_RESOURCES: u32 = 0xC000_009A;

fn with(settings: Settings) -> Server {
    Server::with(settings, prepare)
}

/// An address at which nobody is.
fn address_of(nowhere: &Nowhere) -> Address {
    let host = nowhere.address().to_string();
    Address::of_file(&host, "share", NAME).unwrap()
}

/// One attempt, whatever is asked for afterwards, and wherever else the file is.
#[test]
fn a_refused_login_is_never_tried_again() {
    let nowhere = Nowhere::new();
    for reason in [
        status::LOGON_FAILURE,
        LOCKED_OUT,
        status::ACCESS_DENIED,
        status::INVALID_PARAMETER,
        status::NOT_SUPPORTED,
        0xC000_FFFF,
    ] {
        let refusing = with(Settings {
            refuses_with: Some(reason),
            ..Settings::default()
        });
        let other = with(Settings::default());
        let addresses = vec![address_of(&nowhere), refusing.address(), other.address()];
        let mut target = Smb::new(addresses, login()).unwrap();
        target = target.with_direct_overwriting();
        for call in ALL {
            let result = make(call, &mut target, &User::new());
            assert_eq!(result, Err(TargetError::SignInRefused), "{call:?}");
        }
        let state = refusing.state();
        assert_eq!(state.visits.len(), 1, "{reason:08X}");
        assert_eq!(state.connections, 1);
        assert_eq!(other.state().connections, 0);
    }
}

/// The server checks the proof itself here.
#[test]
fn a_wrong_password() {
    for dialect in [Dialect::Smb3_0_2, Dialect::Smb3_1_1] {
        let server = with(Settings {
            dialect,
            ..Settings::default()
        });
        let login = Login::new(USER, "pass word €".to_owned().into()).unwrap();
        let mut target = Smb::new(vec![server.address()], login).unwrap();
        for _ in 0..3 {
            let result = make(Call::Load, &mut target, &User::new());
            assert_eq!(result, Err(TargetError::SignInRefused));
        }
        assert_eq!(server.state().visits.len(), 1);
    }
}

/// The first answer of a login can be a refusal as well.
#[test]
fn a_login_that_ends_before_the_proof() {
    let server = with(Settings::default());
    server.once(Command::SessionSetup, || Act::Refuse(status::LOGON_FAILURE));
    let mut target = server.target();
    for _ in 0..3 {
        let result = make(Call::Load, &mut target, &User::new());
        assert_eq!(result, Err(TargetError::SignInRefused));
    }
    assert_eq!(server.count(Command::SessionSetup), 1);
}

/// It says nothing about the password, so the next call may try again. This one
/// does not.
#[test]
fn a_server_that_is_busy() {
    let server = with(Settings {
        refuses_with: Some(NO_RESOURCES),
        ..Settings::default()
    });
    let mut target = server.target();
    for count in 1..4 {
        let result = make(Call::Load, &mut target, &User::new());
        assert_eq!(result, Err(TargetError::Refused));
        assert_eq!(server.state().visits.len(), count);
    }
    server.state().settings.refuses_with = None;
    let result = make(Call::Load, &mut target, &User::new()).unwrap();
    assert_eq!(result.as_bytes(), OLD);
    assert_eq!(server.state().visits.len(), 4);
}

#[test]
fn a_user_of_a_domain() {
    for (name, user, domain) in [
        ("Jürgen", "Jürgen", ""),
        ("FAMILIE\\Jürgen", "Jürgen", "FAMILIE"),
    ] {
        let server = with(Settings::default());
        let login = Login::new(name, PASSWORD.to_owned().into()).unwrap();
        let mut target = Smb::new(vec![server.address()], login).unwrap();
        make(Call::Look, &mut target, &User::new()).unwrap();
        let expected = Visit {
            user: user.to_owned(),
            domain: domain.to_owned(),
            previous: 0,
            is_let_in: true,
        };
        assert_eq!(server.state().visits, [expected]);
    }
}

/// Several calls need one login.
#[test]
fn a_session_is_used_again() {
    for settings in [
        Settings::default(),
        Settings {
            dialect: Dialect::Smb3_0,
            encrypts: false,
            ..Settings::default()
        },
    ] {
        let server = with(settings);
        let mut target = server.target();
        for _ in 0..20 {
            make(Call::Look, &mut target, &User::new()).unwrap();
        }
        let state = server.state();
        assert_eq!((state.connections, state.visits.len()), (1, 1));
        assert!(!state.commands().contains(&Command::Echo));
    }
}

/// The server of these tests does not mistake another program on this computer for
/// its client.
#[test]
fn strangers_do_not_count() {
    let server = with(Settings::default());
    let mut stranger = TcpStream::connect(server.host()).unwrap();
    stranger.write_all(b"HEAD / HTTP/1.1\r\n\r\n").unwrap();
    // The server hangs up. What it has not read may turn the end into an error.
    let _ = stranger.read_to_end(&mut Vec::new());
    make(Call::Look, &mut server.target(), &User::new()).unwrap();
    assert_eq!(server.state().connections, 1);
}

#[test]
fn the_first_address_that_works_is_used() {
    let (one, other) = (with(Settings::default()), with(Settings::default()));
    let nowhere = Nowhere::new();
    let addresses = vec![address_of(&nowhere), one.address(), other.address()];
    let mut target = Smb::new(addresses, login()).unwrap();
    make(Call::Look, &mut target, &User::new()).unwrap();
    assert_eq!(one.state().visits.len(), 1);
    assert_eq!(other.state().connections, 0);
    // From now on it is this one, also if it does not answer any more.
    one.script(|_, _| Act::Leave);
    for _ in 0..3 {
        let result = make(Call::Look, &mut target, &User::new());
        assert_eq!(result, Err(TargetError::NotReachable));
    }
    assert_eq!(other.state().connections, 0);
}

/// A server that cannot protect the connection is not used, and it does not learn
/// who has asked. If there is no other one, this is what the user has to know.
#[test]
fn an_address_with_an_old_version() {
    let old = with(Settings {
        dialect: Dialect::Smb2_1,
        encrypts: false,
        ..Settings::default()
    });
    let current = with(Settings::default());
    let addresses = vec![old.address(), current.address()];
    let mut target = Smb::new(addresses, login()).unwrap();
    make(Call::Look, &mut target, &User::new()).unwrap();
    assert_eq!(current.state().visits.len(), 1);

    let nowhere = Nowhere::new();
    for addresses in [
        vec![old.address(), address_of(&nowhere)],
        vec![address_of(&nowhere), old.address()],
    ] {
        let mut target = Smb::new(addresses, login()).unwrap();
        let result = make(Call::Look, &mut target, &User::new());
        assert_eq!(result, Err(TargetError::Unprotected));
    }
    assert_eq!(old.count(Command::SessionSetup), 0);
}

#[test]
fn there_is_no_such_share() {
    let server = with(Settings::default());
    server.once(Command::TreeConnect, || {
        Act::Refuse(status::BAD_NETWORK_NAME)
    });
    let mut target = server.target();
    let result = make(Call::Look, &mut target, &User::new());
    assert_eq!(result, Err(TargetError::NoFolder));
    // The share is there again, for example because its disk is.
    make(Call::Look, &mut target, &User::new()).unwrap();
    server.once(Command::TreeConnect, || Act::Refuse(status::ACCESS_DENIED));
    let mut target = server.target();
    let result = make(Call::Look, &mut target, &User::new());
    assert_eq!(result, Err(TargetError::NotAllowed));
    assert_eq!(server.state().visits.len(), 3);
}
