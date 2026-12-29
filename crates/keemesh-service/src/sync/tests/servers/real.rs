//! The setup and the first syncs against a real server (TEST-21).
//!
//! It is not part of the usual tests, because it needs a server:
//!
//! ```text
//! KEEMESH_SETUP_KIND=<webdav, smb, nextcloud or owncloud> \
//! KEEMESH_SETUP_ADDRESS=<what is typed into the field for the address> \
//! KEEMESH_SETUP_FOLDER=<path of an existing folder; for smb with the share> \
//! KEEMESH_SETUP_LOGIN=<file with the login> \
//! KEEMESH_SETUP_CERTIFICATE=<SHA-256 of the certificate of the server> \
//! cargo test -p keemesh-service --lib -- --ignored --exact \
//!     sync::tests::servers::real::against_a_real_server --nocapture
//! ```
//!
//! With `the_folders_of_a_real_server` at the end instead, only the way through the
//! folders is tried out, from the top to the folder. It signs in once and changes
//! nothing. The names of the folders are not shown.
//!
//! For smb the file has the lines "username = ", "password = " and perhaps
//! "domain = ". For all others it has the format netrc with an entry for this host.
//!
//! What the server shows is told before the login is sent. If its certificate is not
//! the expected one, nothing is sent. The first login that is refused ends the run.
//! The database has a name of its own that begins with "keemesh-test-". It is deleted
//! at the end, unless a login was refused.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use super::*;
use crate::testing::support::{
    login_file,
    real::{Run, note, variable},
};
use keemesh_sync::target::{Folder, Place};

/// What the user would type, and what is expected.
struct Typed {
    kind: ServerKind,
    entry: ServerEntry,
    password: String,
    certificate: Option<CertificateFingerprint>,
}

impl Typed {
    /// Every step of the setup up to the place for the configuration.
    fn set_up(&self, expected: Expected) -> (ServerSetup, CheckedPlace) {
        let control = JobControl::default();
        let mut setup = self.entry.read(self.kind, expected).unwrap();
        self.agree(&mut setup);
        if let Some(concern) = setup.sign_in(&secret(&self.password), &control).unwrap() {
            note(&format!("to agree to: {concern:?}"));
            setup.agree(&concern);
        }
        let checked = setup.finish().unwrap();
        (setup, checked)
    }

    /// Looks at the server, and agrees to everything but another certificate.
    fn agree(&self, setup: &mut ServerSetup) {
        for concern in setup.look(&JobControl::default()).unwrap() {
            if let Concern::Certificate { certificate, .. } = &concern {
                note(&format!("certificate: {}", certificate.fingerprint));
                let is_expected = self.certificate == Some(certificate.fingerprint);
                assert!(is_expected, "NOT RUN: it is not the expected certificate");
            } else {
                note(&format!("to agree to: {concern:?}"));
            }
            setup.agree(&concern);
        }
    }
}

#[test]
#[ignore = "NOT RUN: needs a server, see the module `real`"]
fn against_a_real_server() {
    run(&Run::new(false), &Home::new_with_real_breaks(), typed());
}

#[test]
#[ignore = "NOT RUN: needs a server, see the module `real`"]
fn the_folders_of_a_real_server() {
    walk(&typed());
}

/// What the environment says.
fn typed() -> Typed {
    let kind = variable("KEEMESH_SETUP_KIND");
    let kind = ServerKind::ALL.iter().find(|known| known.code() == kind);
    let kind = *kind.expect("NOT RUN: the kind of the server is not known");
    let address = variable("KEEMESH_SETUP_ADDRESS");
    let Ok(text) = fs::read_to_string(variable("KEEMESH_SETUP_LOGIN")) else {
        panic!("NOT RUN: the file with the login cannot be read");
    };
    let login = if kind == ServerKind::Smb {
        login_file::lines(&text)
    } else {
        let host = address
            .split_once("://")
            .map_or(&*address, |(_, rest)| rest);
        let host = host.split(['/', ':']).next().unwrap_or_default();
        login_file::netrc(&text, host)
    };
    let (user, password) = login.expect("NOT RUN: the file has no login for this server");
    let certificate = std::env::var("KEEMESH_SETUP_CERTIFICATE").ok();
    let folder = variable("KEEMESH_SETUP_FOLDER");
    Typed {
        kind,
        entry: ServerEntry {
            address,
            path: folder.trim_matches('/').to_owned(),
            user,
            ..ServerEntry::default()
        },
        password,
        certificate: certificate.map(|text| {
            let print = CertificateFingerprint::parse(&text);
            print.expect("NOT RUN: the certificate is no checksum")
        }),
    }
}

/// Goes from the top to the folder as a user does, and looks at every folder on the
/// way. Returns how many lists there were.
fn walk(typed: &Typed) -> usize {
    let control = JobControl::default();
    let mut setup = typed.entry.read_server(typed.kind).unwrap();
    typed.agree(&mut setup);
    let mut browser = setup.browse(&secret(&typed.password)).unwrap();
    let whole = typed.entry.path.split('/').map(str::to_owned);
    let whole: Vec<String> = whole.collect();
    let mut count = 0;
    let mut list = |path: &[String]| {
        let start = SystemTime::now();
        let folder = browser.list(path, &control);
        count += 1;
        let time = start.elapsed().unwrap_or_default();
        if let Err(error) = &folder {
            note(&format!(
                "level {}: {} after {time:.1?}",
                path.len(),
                error.code()
            ));
            assert!(!ends_the_way(error), "the first problem ends the run");
        }
        folder.inspect(|folder| {
            let folders = folder.items.iter().filter(|item| item.is_folder).count();
            let databases = folder.items.len() - folders;
            note(&format!(
                "level {}: {folders} folders and {databases} databases after {time:.1?}, more: \
                 {}",
                path.len(),
                folder.has_more
            ));
        })
    };
    for (level, next) in whole.iter().enumerate() {
        match list(&whole[..level]) {
            Ok(folder) => {
                let is_there = folder
                    .items
                    .iter()
                    .any(|it| it.is_folder && it.name == *next);
                note(&format!("the next folder is in the list: {is_there}"));
                assert!(
                    is_there || folder.has_more,
                    "a folder on the way is missing"
                );
            }
            // A server need not tell its shares, or what is above the folder.
            Err(error) => assert_eq!(error.code(), "target-not-allowed"),
        }
    }
    list(&whole).unwrap();
    let missing = [&whole[..], &["keemesh-test-missing".to_owned()]].concat();
    assert_eq!(list(&missing).unwrap_err().code(), "target-no-folder");
    // It goes on after that, back to the top as well.
    list(&whole).unwrap();
    let _ = list(&[]);
    note("everything is right, with one login for all of it");
    count
}

fn run(run: &Run, home: &Home, mut typed: Typed) {
    typed.entry.path = format!("{}/{}", typed.entry.path, run.database());
    let (setup, checked) = typed.set_up(Expected::Nothing);
    note("the server is set up for a new file");
    let result = catch_unwind(AssertUnwindSafe(|| {
        let mut one = home.device("first");
        use_place(&mut one, checked, &typed.password);
        one.enter("from one");
        one.sync_well();
        note("the database is there");
        let (_, checked) = typed.set_up(Expected::Database);
        let mut two = home.device("second");
        use_place(&mut two, checked, &typed.password);
        two.enter("from two");
        two.sync_well();
        one.sync_well();
        assert_eq!(one.titles(), two.titles());
        note("two devices have the same entries");
        home.restart(&mut one);
        one.enter("after a restart");
        one.sync_well();
        note("it goes on after a restart");
    }));
    let text = result.as_ref().err().and_then(|error| {
        let text = error.downcast_ref::<String>().map(String::as_str);
        text.or_else(|| error.downcast_ref::<&str>().copied())
    });
    if text.is_some_and(|text| text.contains("sign-in-refused")) {
        note("a login was refused, so the files are NOT deleted");
    } else {
        let left = clean(run, setup.place(), &typed.password);
        note(&format!("{left} files were left and are deleted now"));
    }
    if let Err(error) = result {
        resume_unwind(error);
    }
    note("everything is right");
}

/// Deletes the files of this run and no other ones.
fn clean(run: &Run, place: &ServerPlace, password: &str) -> usize {
    let control = JobControl::default();
    let mut target = place.access(password, false).unwrap();
    let list = target.list(Folder::OfDatabase, &control).unwrap();
    let names = list.items.into_iter().map(|item| item.name);
    let mine: Vec<String> = names.filter(|name| run.is_mine(name)).collect();
    for name in &mine {
        target.delete(Place::Beside(name), &control).unwrap();
    }
    mine.len()
}

/// The test itself is right and leaves nothing.
#[test]
fn against_the_server_of_the_other_tests() {
    let home = Home::new();
    let identity = Identity::alone(&Text::default());
    let dav = serve(&home.family, Some(&identity));
    dav.disk.lock().unwrap().put("of somebody else", b"x");
    let typed = Typed {
        kind: ServerKind::WebDav,
        entry: entry(&dav.typed("https://"), "dav"),
        password: LOGIN.to_owned(),
        certificate: Some(identity.fingerprint()),
    };
    run(&Run::new(false), &home, typed);
    assert_eq!(dav.disk.lock().unwrap().names(), ["of somebody else"]);
}

/// Over both protocols, and without a change.
#[test]
fn the_folders_of_the_servers_of_the_other_tests() {
    use crate::testing::smb::server as share;

    let home = Home::new();
    let identity = Identity::alone(&Text::default());
    let dav = serve(&home.family, Some(&identity));
    dav.disk.lock().unwrap().folders.insert("Drive/".to_owned());
    let mut typed = Typed {
        kind: ServerKind::WebDav,
        entry: entry(&(dav.typed("https://") + "/dav"), "Drive"),
        password: LOGIN.to_owned(),
        certificate: Some(identity.fingerprint()),
    };
    assert_eq!(walk(&typed), dav.logins());
    typed.certificate = None;
    assert!(catch_unwind(AssertUnwindSafe(|| walk(&typed))).is_err());
    assert_eq!(dav.logins(), 0);

    let server = share::Server::new(share::Settings::default());
    walk(&Typed {
        kind: ServerKind::Smb,
        entry: ServerEntry {
            address: server.host(),
            path: format!("{}/{}", share::SHARE, share::FOLDER),
            user: share::USER.to_owned(),
            ..ServerEntry::default()
        },
        password: share::PASSWORD.to_owned(),
        certificate: None,
    });
    assert_eq!(server.state().visits.len(), 1);
}
