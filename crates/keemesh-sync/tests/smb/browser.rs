//! The way through the shares and folders of a server before there is a target
//! (9.4).

use keemesh_sync::{
    browse::Browse,
    smb::Browser,
    target::{Listed, Result, TargetError},
};
use smb2::types::{Command, Dialect};

use crate::{
    disk::status,
    server::{Act, FOLDER, SHARE, Server, Settings, login},
    shares::kind,
    support::control::User,
};

const OTHER: &str = "Zweite Freigabe";

/// Two shares for everybody, and some that nobody is meant to see.
fn server(settings: Settings) -> Server {
    let server = Server::with(settings, |disk| {
        disk.folders.push(format!("{FOLDER}\\Kinder"));
        disk.put("a.kdbx", b"x");
        disk.put(&format!("{FOLDER}\\b.kdbx"), b"x");
    });
    server.state().shares.all = [
        ("ADMIN$", kind::DISK | kind::SPECIAL),
        (SHARE, kind::DISK),
        ("Drucker", kind::PRINTER),
        ("IPC$", kind::PIPES | kind::SPECIAL),
        ("geheim$", kind::DISK),
        ("special", kind::DISK | kind::SPECIAL),
        (OTHER, kind::DISK),
    ]
    .map(|(name, kind)| (name.to_owned(), kind))
    .into();
    server
}

fn browser(server: &Server) -> Browser {
    Browser::new(vec![server.address()], login()).unwrap()
}

/// The names in a folder, those of folders with a slash.
fn list(browser: &mut Browser, path: &[&str]) -> Result<Vec<String>> {
    list_for(browser, path, &User::new())
}

fn list_for(browser: &mut Browser, path: &[&str], user: &User) -> Result<Vec<String>> {
    let path: Vec<String> = path.iter().map(ToString::to_string).collect();
    let name = |it: Listed| it.name + if it.is_folder { "/" } else { "" };
    let items = browser.list(&path, user)?.into_iter();
    let mut names: Vec<String> = items.map(name).collect();
    names.sort();
    Ok(names)
}

/// All of it with one login, on one connection.
#[test]
fn from_the_shares_to_a_folder() {
    for encrypts in [true, false] {
        let server = server(Settings {
            encrypts,
            ..Settings::default()
        });
        let mut browser = browser(&server);
        let mut list = |path: &[&str]| list(&mut browser, path).unwrap();
        let shares = [format!("{SHARE}/"), format!("{OTHER}/")];
        let top = [format!("{FOLDER}/"), "a.kdbx".to_owned()];
        let below = ["Kinder/", "b.kdbx"];
        assert_eq!(list(&[]), shares);
        assert_eq!(list(&[SHARE]), top);
        assert_eq!(list(&[SHARE, FOLDER]), below);
        assert_eq!(list(&[SHARE, FOLDER, "Kinder"]), [""; 0]);
        assert_eq!(list(&[OTHER, FOLDER]), below);
        assert_eq!(list(&[]), shares);
        assert_eq!(list(&[OTHER]), top);
        let state = server.state();
        assert_eq!((state.visits.len(), state.connections), (1, 1));
        assert_eq!(state.shares.visited, [SHARE, OTHER]);
    }
}

#[test]
fn what_is_no_name_is_not_asked_for() {
    let server = server(Settings::default());
    let mut browser = browser(&server);
    for name in ["", ".", "..", "a\\b", "a/b", "..\\..", "a\n", "a:b", "a*"] {
        for path in [&[name][..], &[SHARE, name], &[name, FOLDER]] {
            let result = list(&mut browser, path);
            assert_eq!(result, Err(TargetError::Refused), "{path:?}");
        }
    }
    assert_eq!(server.state().connections, 0);
}

/// A share with a name that could lead somewhere else is not even shown.
#[test]
fn a_share_with_a_name_that_is_none() {
    let server = server(Settings::default());
    let names = ["..", "a\\b", "a/b", "x\u{7}", "", "good"];
    let shares = names.map(|name| (name.to_owned(), kind::DISK));
    server.state().shares.all = shares.into();
    assert_eq!(list(&mut browser(&server), &[]).unwrap(), ["good/"]);
}

/// Whoever knows the name of the share can still go there, with the same login.
#[test]
fn a_server_that_does_not_tell_its_shares() {
    for refusal in [status::ACCESS_DENIED, status::NAME_NOT_FOUND, 0] {
        let server = server(Settings::default());
        if refusal == 0 {
            server.state().shares.all.retain(|(name, _)| name == "IPC$");
        } else {
            server.state().shares.refuses_with = Some(refusal);
        }
        let mut browser = browser(&server);
        let result = list(&mut browser, &[]);
        let expected = if refusal == status::NAME_NOT_FOUND {
            TargetError::Missing
        } else {
            TargetError::NotAllowed
        };
        assert_eq!(result, Err(expected));
        let share = (SHARE.to_owned(), kind::DISK);
        server.state().shares.all.push(share);
        assert!(list(&mut browser, &[SHARE, FOLDER]).is_ok());
        assert_eq!(server.state().visits.len(), 1);
    }
}

#[test]
fn a_share_or_a_folder_that_is_not_there() {
    let server = server(Settings::default());
    let mut browser = browser(&server);
    for path in [&["nowhere"][..], &[SHARE, "nowhere"], &["nowhere", "x"]] {
        let result = list(&mut browser, path);
        assert_eq!(result, Err(TargetError::NoFolder), "{path:?}");
    }
    assert!(list(&mut browser, &[SHARE]).is_ok());
    assert_eq!(server.state().visits.len(), 1);
}

#[test]
fn a_refused_login_is_the_only_one() {
    let server = server(Settings {
        refuses_with: Some(status::LOGON_FAILURE),
        ..Settings::default()
    });
    let mut browser = browser(&server);
    for path in [&[][..], &[SHARE], &[]] {
        let result = list(&mut browser, path);
        assert_eq!(result, Err(TargetError::SignInRefused));
    }
    let state = server.state();
    assert_eq!((state.visits.len(), state.connections), (1, 1));
}

/// After a cancellation nobody knows what is still under way. The next list has a
/// new session, which ends the old one.
#[test]
fn a_cancelled_list() {
    let server = server(Settings {
        is_slow_to_notice: true,
        ..Settings::default()
    });
    let mut browser = browser(&server);
    assert!(list(&mut browser, &[SHARE]).is_ok());
    for (command, path) in [
        (Command::QueryDirectory, &[SHARE, FOLDER][..]),
        (Command::Read, &[]),
        (Command::TreeConnect, &[OTHER]),
    ] {
        server.once(command, || Act::Ignore);
        let user = User::new();
        let call = || list_for(&mut browser, path, &user);
        let result = server.during(command, call, || user.cancel());
        assert_eq!(result, Err(TargetError::Cancelled), "{command:?}");
    }
    assert!(list(&mut browser, &[SHARE, FOLDER]).is_ok());
    let state = server.state();
    let previous: Vec<bool> = state.visits.iter().map(|it| it.previous != 0).collect();
    assert_eq!(previous, [false, true, true, true]);
    assert_eq!(state.sessions.len(), 1);
}

/// Whatever comes out of the pipe: it is an error and not a wrong list.
#[test]
fn an_answer_about_shares_that_makes_no_sense() {
    for length in [0, 1, 40, 60, 100] {
        let server = server(Settings::default());
        server.nth(Command::Read, 1, move || {
            Act::Alter(Box::new(move |answer| {
                // The list is what follows the head of the answer.
                answer.body.truncate(16 + length);
                let length = u32::try_from(length).unwrap();
                answer.body[4..8].copy_from_slice(&length.to_le_bytes());
            }))
        });
        let mut browser = browser(&server);
        let result = list(&mut browser, &[]);
        assert_eq!(result, Err(TargetError::Refused), "{length}");
    }
}

/// Nobody signs in with an old version before the user has agreed (NET-20).
#[test]
fn an_old_version_needs_consent() {
    let server = server(Settings {
        dialect: Dialect::Smb2_1,
        encrypts: false,
        ..Settings::default()
    });
    assert_eq!(
        list(&mut browser(&server), &[]),
        Err(TargetError::Unprotected)
    );
    assert_eq!(server.state().visits, []);
    assert!(list(&mut browser(&server).with_old_versions(), &[]).is_ok());
    assert_eq!(format!("{:?}", browser(&server)), "Browser { .. }");
}
