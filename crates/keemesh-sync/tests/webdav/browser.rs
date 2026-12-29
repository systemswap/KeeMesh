//! The way through the folders of a server before there is a target (9.4).

use keemesh_sync::{
    browse::Browse,
    target::{Result, TargetError},
    tls::Trust,
    webdav::{Browser, Login},
};

use crate::{
    disk::{Disk, Quirks, serve},
    server::Server,
    support::{control::User, http::Answer},
};

fn browser(server: &Server, login: Option<Login>) -> Browser {
    let browser = Browser::new(vec![server.route(Trust::Authorities)], login).unwrap();
    browser.with_readable_password()
}

/// The names in a folder, those of folders with a slash.
fn list(browser: &mut Browser, path: &[&str]) -> Result<Vec<String>> {
    let path: Vec<String> = path.iter().map(ToString::to_string).collect();
    let items = browser.list(&path, &User::new())?.into_iter();
    let name = |it: keemesh_sync::target::Listed| it.name + if it.is_folder { "/" } else { "" };
    let mut names: Vec<String> = items.map(name).collect();
    names.sort();
    Ok(names)
}

#[test]
fn from_folder_to_folder() {
    let disk = Disk::new(Quirks::default());
    {
        let mut disk = disk.lock().unwrap();
        for folder in ["Drive/", "Drive/Müsli & 50%/", "Empty/"] {
            disk.folders.insert(folder.to_owned());
        }
        for file in ["a.kdbx", "Drive/b.txt", "Drive/Müsli & 50%/c.kdbx"] {
            disk.put(file, b"x");
        }
    }
    let server = serve(&disk);
    let mut browser = browser(&server, None);
    let mut list = |path: &[&str]| list(&mut browser, path);
    assert_eq!(list(&[]).unwrap(), ["Drive/", "Empty/", "a.kdbx"]);
    assert_eq!(list(&["Drive"]).unwrap(), ["Müsli & 50%/", "b.txt"]);
    assert_eq!(list(&["Drive", "Müsli & 50%"]).unwrap(), ["c.kdbx"]);
    assert_eq!(list(&["Empty"]).unwrap(), [""; 0]);
    assert_eq!(list(&["Drive", "gone"]), Err(TargetError::NoFolder));
    // Back again, from the same beginning.
    assert_eq!(list(&[]).unwrap(), ["Drive/", "Empty/", "a.kdbx"]);
    assert_eq!(server.methods(), ["PROPFIND"; 6]);
}

/// Nothing that could lead somewhere else becomes a part of an address.
#[test]
fn what_is_no_name_is_not_asked_for() {
    let server = serve(&Disk::new(Quirks::default()));
    let mut browser = browser(&server, None);
    for name in ["", ".", "..", "a/b", "/", "../..", "a\0"] {
        for path in [&[name][..], &["Drive", name], &[name, "Drive"]] {
            let result = list(&mut browser, path);
            assert_eq!(result, Err(TargetError::Refused), "{path:?}");
        }
    }
    assert_eq!(server.connections(), 0);
}

#[test]
fn a_refused_login_is_the_only_one() {
    let server =
        Server::answering(|_| Answer::new(401).with("WWW-Authenticate", "Basic realm=\"files\""));
    let login = Login::new("maria".to_owned(), "wrong".to_owned().into());
    let mut browser = browser(&server, login);
    for path in [&[][..], &["Drive"], &[]] {
        assert_eq!(list(&mut browser, path), Err(TargetError::SignInRefused));
    }
    let requests = server.requests();
    let logins = requests
        .iter()
        .filter(|it| it.header("Authorization").is_some());
    assert_eq!((requests.len(), logins.count()), (2, 1));
}

/// How to sign in is asked only once. The name and the password themselves are a
/// part of every request over HTTP.
#[test]
fn the_way_to_sign_in_is_found_once() {
    let disk = Disk::new(Quirks::default());
    disk.lock().unwrap().folders.insert("Drive/".to_owned());
    let server = Server::answering(move |request| {
        if request.header("Authorization").is_none() {
            return Answer::new(401).with("WWW-Authenticate", "Basic realm=\"files\"");
        }
        disk.lock().unwrap().answer(request)
    });
    let login = Login::new("maria".to_owned(), "right".to_owned().into());
    let mut browser = browser(&server, login);
    for path in [&[][..], &["Drive"], &[]] {
        assert!(list(&mut browser, path).is_ok());
    }
    assert_eq!(server.connections(), 4);
}

/// Without the consent of the user the password does not go out in a readable form.
#[test]
fn a_readable_password_needs_consent() {
    let server =
        Server::answering(|_| Answer::new(401).with("WWW-Authenticate", "Basic realm=\"files\""));
    let login = Login::new("maria".to_owned(), "secret".to_owned().into());
    let mut browser = Browser::new(vec![server.route(Trust::Authorities)], login).unwrap();
    assert_eq!(list(&mut browser, &[]), Err(TargetError::Unprotected));
    let requests = server.requests();
    assert!(
        requests
            .iter()
            .all(|it| it.header("Authorization").is_none())
    );
    assert_eq!(format!("{browser:?}"), "Browser { .. }");
}
