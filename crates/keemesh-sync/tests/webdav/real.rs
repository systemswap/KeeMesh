//! The same calls against a real server (TEST-21).
//!
//! It is not part of the usual tests, because it needs a server:
//!
//! ```text
//! KEEMESH_WEBDAV_FOLDER=<address of an existing folder, https://…> \
//! KEEMESH_WEBDAV_LOGIN=<file in the format netrc with an entry for this host> \
//! KEEMESH_WEBDAV_CERTIFICATE=<SHA-256 of the certificate of the server> \
//! cargo test -p keemesh-sync --test webdav -- --ignored --exact \
//!     real::against_a_real_server --nocapture
//! ```
//!
//! Without the last variable nothing is sent. The test only shows which certificate
//! the server has. If it is not the expected one, nothing is sent either. An address
//! with `http://` needs no certificate, and the login can be read on the way.
//!
//! What it does with files is in the module `support::real`, and also what happens
//! to them at the end. In addition it creates a folder with a name of the same kind.
//!
//! No login is wrong if the variables are right. The first one that is refused ends
//! the run. The first question of every connection to a server has no login, though,
//! because only the answer tells how to sign in. There are [`WITHOUT_LOGIN`] of them,
//! and some servers count them as well. The content of the file with the login is not
//! shown, and neither is the address.

use std::{
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    time::Duration,
};

use keemesh_sync::{
    setup::Patience,
    target::{Condition, Control, Place, Target},
    tls::{CertificateFingerprint, Trust},
    webdav::{Address, Login, Route, WebDav, certificate_of},
};

use crate::{
    raw::Raw,
    support::real::{Run, Watched, difference, note, variable},
};

const FOLDER: &str = "KEEMESH_WEBDAV_FOLDER";
const LOGIN: &str = "KEEMESH_WEBDAV_LOGIN";
const CERTIFICATE: &str = "KEEMESH_WEBDAV_CERTIFICATE";

/// How many questions without a login a run asks.
const WITHOUT_LOGIN: usize = 4;

/// Where the test takes place.
struct Scene {
    /// The address with a slash at the end.
    folder: String,
    /// The name and the password.
    login: (String, String),
    /// The checksum of the certificate that the server has to have.
    certificate: Option<String>,
    run: Run,
}

/// The host in an address, with its port, and the path of the folder.
fn parts(address: &str) -> (&str, &str) {
    let rest = address.split_once("://").map(|(_, rest)| rest);
    let rest = rest.expect("NOT RUN: the folder is no address");
    rest.split_at(rest.find('/').unwrap_or(rest.len()))
}

/// Reads the words of a file in the format netrc. Some are in quotation marks.
fn words(text: &str) -> Vec<String> {
    let lines = text.lines().filter(|line| !line.starts_with('#'));
    let mut words = Vec::new();
    for line in lines {
        let mut letters = line.chars().peekable();
        while let Some(first) = letters.next() {
            if first.is_whitespace() {
                continue;
            }
            let is_quoted = first == '"';
            let mut word = String::new();
            if !is_quoted {
                word.push(first);
            }
            while let Some(letter) = letters.next() {
                match letter {
                    '"' if is_quoted => break,
                    '\\' if is_quoted => word.extend(letters.next()),
                    letter if letter.is_whitespace() && !is_quoted => break,
                    letter => word.push(letter),
                }
            }
            words.push(word);
        }
    }
    words
}

/// The login for this host, and for no other one.
fn login_in(text: &str, host: &str) -> Option<(String, String)> {
    let words = words(text);
    let (mut user, mut password) = (None, None);
    let mut is_here = false;
    for pair in words.windows(2) {
        match pair[0].as_str() {
            "machine" => is_here = pair[1].eq_ignore_ascii_case(host),
            "login" if is_here => user = user.or_else(|| Some(pair[1].clone())),
            "password" if is_here => password = password.or_else(|| Some(pair[1].clone())),
            _ => {}
        }
    }
    user.zip(password)
}

impl Scene {
    fn new(folder: &str, login: (String, String), certificate: Option<String>) -> Self {
        Self {
            folder: format!("{}/", folder.trim_end_matches('/')),
            login,
            certificate,
            // Not every server listens to every condition, and the procedure can do
            // without some of them.
            run: Run::new(false),
        }
    }

    fn is_encrypted(&self) -> bool {
        self.address("").is_encrypted()
    }

    fn address(&self, below: &str) -> Address {
        let path = format!("{below}/{}", self.run.database());
        let address = Address::of_file(&self.folder, &path);
        address.expect("NOT RUN: the folder is no address")
    }

    /// The target in the folder of the test, or in one below it. Its first question
    /// has no login.
    fn target(&self, below: &str, checks_versions: bool) -> Watched<'_, WebDav> {
        let fingerprint = self.certificate.as_deref();
        let fingerprint = fingerprint.map(|it| CertificateFingerprint::parse(it).unwrap());
        let route = Route {
            address: self.address(below),
            trust: fingerprint.map_or(Trust::Authorities, Trust::Exactly),
            checks_versions,
        };
        let (user, password) = self.login.clone();
        let login = Login::new(user, password.into());
        let login = login.expect("NOT RUN: the login cannot be sent");
        let target = WebDav::new(vec![route], Some(login)).unwrap();
        self.run.watch(target.with_readable_password())
    }

    fn raw(&self) -> Raw {
        let bytes = self.certificate.as_ref().map(|text| {
            let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
            let digits = String::from_utf8(digits).unwrap();
            std::array::from_fn(|at| u8::from_str_radix(&digits[2 * at..2 * at + 2], 16).unwrap())
        });
        Raw::new(parts(&self.folder).0, bytes)
    }

    /// The path of a file or folder with a simple name, as it is sent.
    fn path(&self, name: &str) -> String {
        let bytes = parts(&self.folder).1.bytes().map(|byte| {
            if byte.is_ascii_graphic() {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        });
        bytes.collect::<String>() + name
    }
}

#[test]
#[ignore = "NOT RUN: needs a server, see the module `real`"]
fn against_a_real_server() {
    let folder = variable(FOLDER);
    let Ok(text) = std::fs::read_to_string(variable(LOGIN)) else {
        panic!("NOT RUN: the file with the login cannot be read");
    };
    let (host, _) = parts(&folder);
    let host = host.rsplit_once(':').map_or(host, |(host, _)| host);
    let Some(login) = login_in(&text, host) else {
        panic!("NOT RUN: the file has no login for this host");
    };
    run(&Scene::new(&folder, login, std::env::var(CERTIFICATE).ok()));
}

fn run(scene: &Scene) {
    let steps = &scene.run;
    if scene.is_encrypted() {
        check_certificate(scene);
    } else {
        note("NOT ENCRYPTED: the login can be read on the way");
    }
    let raw = scene.raw();
    let first = raw.ask("PROPFIND", &scene.path(""), "0", None);
    note(&format!(
        "without a login: {}, ways to sign in: {:?}, encryption: {:?}",
        first.status,
        first.schemes(),
        first.encryption
    ));
    let is_basic = |scheme: &String| scheme.eq_ignore_ascii_case("basic");
    assert_eq!(
        first.status, 401,
        "NOT RUN: the server does not ask who is there"
    );
    assert!(
        first.schemes().iter().any(is_basic),
        "NOT RUN: every request would need a question without a login"
    );

    let mut one = scene.target("", false);
    steps.first_look(&mut one);
    steps.finish(&mut one, |one| {
        let findings = one.target.examine(&steps.person()).unwrap();
        note(&format!("{findings:?}"));
        steps.files(one);
        steps.many_sizes(one);
        versions(steps, one);
        a_folder(scene, &raw, one);
        steps.a_cancelled_write(one, 3);
        steps.a_missing_folder(&mut scene.target(&steps.beside(" missing"), false));
        // One device writes beside the database and renames, the other one with a
        // condition if the server checks it.
        let mut other = scene.target("", findings.checks_versions);
        steps.two_devices(one, &mut other);
    });
    note(&format!(
        "{WITHOUT_LOGIN} questions had no login. Whether the server counts them is in its \
         own records"
    ));
}

/// Nothing is sent if it is not exactly the right one.
fn check_certificate(scene: &Scene) {
    let person = &scene.run.person();
    let certificate = certificate_of(&scene.address(""), Patience::default(), person);
    let certificate = certificate.expect("the server shows no certificate");
    let days = |moment: Option<_>| moment.map(|moment| difference(person.now(), moment));
    note(&format!(
        "the certificate has the SHA-256 {}, the system trusts it: {}, valid from now {:?} \
         until now {:?}",
        certificate.fingerprint,
        certificate.is_trusted,
        days(certificate.valid_from),
        days(certificate.valid_until)
    ));
    let Some(expected) = &scene.certificate else {
        panic!("NOT RUN: nothing was sent, because the variable {CERTIFICATE} is missing");
    };
    let expected = CertificateFingerprint::parse(expected);
    let expected = expected.expect("NOT RUN: this is no SHA-256");
    assert!(
        certificate.fingerprint == expected,
        "NOT RUN: nothing was sent, because this is another certificate"
    );
}

/// How the versions of the server look, and when a condition can hold (NET-16).
fn versions(steps: &Run, target: &mut WebDavOfRun<'_>) {
    let person = &steps.person();
    let name = steps.beside(" version.kdbx");
    let place = Place::Beside(&name);
    let version = |target: &mut WebDavOfRun<'_>| {
        let look = target.look(place, person).unwrap();
        look.unwrap().attributes.version
    };
    target
        .write(place, b"1", Condition::IfMissing, person)
        .unwrap();
    let Some(first) = version(target) else {
        note("the server has no versions");
        return target.delete(place, person).unwrap();
    };
    note(&format!("the version right after a write: {first:?}"));
    let start = person.uptime();
    let mut last = first.clone();
    while last.is_weak && person.uptime().saturating_sub(start) < Duration::from_secs(10) {
        person.pause(Duration::from_millis(100));
        last = version(target).unwrap();
    }
    let time = person.uptime().saturating_sub(start);
    note(&format!("the version after {time:.1?}: {last:?}"));
    let overwrite = Condition::OverwriteUnseen;
    let quick: Vec<_> = [b"2", b"3"]
        .into_iter()
        .map(|content| {
            target.write(place, content, overwrite, person).unwrap();
            version(target).unwrap()
        })
        .collect();
    note(&format!(
        "two writes of the same size in a row have different versions: {}",
        quick[0].value.trim_start_matches("W/") != quick[1].value.trim_start_matches("W/")
    ));
    target.delete(place, person).unwrap();
}

type WebDavOfRun<'a> = Watched<'a, WebDav>;

/// What happens to a folder if a file is to be deleted (RFC 4918, section 9.6.1).
fn a_folder(scene: &Scene, raw: &Raw, target: &mut WebDavOfRun<'_>) {
    let steps = &scene.run;
    let name = steps.beside("-folder");
    let path = scene.path(&name) + "/";
    let login = Some(&scene.login);
    let made = raw.ask("MKCOL", &path, "0", login).status;
    let result = catch_unwind(AssertUnwindSafe(|| {
        assert_eq!(made, 201);
        let inside = raw.ask("PUT", &(path.clone() + "file"), "0", login);
        assert!(matches!(inside.status, 200..=204));
        let deletion = target.delete(Place::Beside(&name), &steps.person());
        let left = raw.ask("PROPFIND", &(path.clone() + "file"), "0", login);
        note(&format!(
            "deleting a folder like a file: {deletion:?}, and its content is there: {}",
            left.status == 207
        ));
    }));
    let deletion = raw.ask("DELETE", &path, "infinity", login).status;
    let left = raw.ask("PROPFIND", &path, "0", login).status;
    if let Err(error) = result {
        resume_unwind(error);
    }
    assert_eq!(left, 404, "the folder is still there, {deletion}");
}

mod with_our_own_server {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::{
        certificates::nas,
        disk::{Disk, Quirks, Versions},
        server::Server,
        support::{certificate::Version, http::Answer},
    };

    const BASIC: &str = "Basic c29tZWJvZHk6c2VjcmV0";

    fn login() -> (String, String) {
        ("somebody".to_owned(), "secret".to_owned())
    }

    /// A server that wants to know who is there.
    fn server(quirks: Quirks) -> (Server, Arc<Mutex<Disk>>, String) {
        let disk = Disk::new(quirks);
        disk.lock().unwrap().put("of somebody else", b"x");
        let shared = Arc::clone(&disk);
        let identity = nas();
        let fingerprint = identity.fingerprint().to_string();
        let encryption = Some(identity.server(Version::Tls13));
        let server = Server::new(encryption, move |visit| {
            let Some(request) = visit.request() else {
                return;
            };
            let answer = match request.header("Authorization") {
                Some(BASIC) => shared.lock().unwrap().answer(&request),
                _ => Answer::new(401).with("WWW-Authenticate", "Basic realm=\"x\""),
            };
            answer.send(&mut *visit.stream);
        });
        (server, disk, fingerprint)
    }

    fn scene(server: &Server, certificate: Option<String>) -> Scene {
        let folder = format!("https://127.0.0.1:{}/my%20folder", server.port());
        let mut scene = Scene::new(&folder, login(), certificate);
        scene.run = scene.run.without_waiting();
        scene
    }

    fn without_login(server: &Server) -> usize {
        let requests = server.requests();
        let logins = requests.iter().map(|it| it.header("Authorization"));
        logins.filter(Option::is_none).count()
    }

    /// The test itself is right, it leaves nothing, and it asks as often without a
    /// login as it says.
    #[test]
    fn against_the_server_of_the_other_tests() {
        for quirks in [
            Quirks::default(),
            Quirks {
                versions: Versions::WeakAtFirst(3),
                deletes_folders: true,
                ..Quirks::default()
            },
            Quirks {
                versions: Versions::None,
                ignores_if_none_match: true,
                ignores_overwrite: true,
                ..Quirks::default()
            },
        ] {
            let (server, disk, fingerprint) = server(quirks);
            run(&scene(&server, Some(fingerprint)));
            assert_eq!(disk.lock().unwrap().names(), ["of somebody else"]);
            assert_eq!(without_login(&server), WITHOUT_LOGIN);
        }
    }

    /// A refused login is the only one, and nothing is tried to clean up.
    #[test]
    fn a_real_server_that_refuses_the_login() {
        let (server, _, fingerprint) = server(Quirks::default());
        let mut scene = scene(&server, Some(fingerprint));
        scene.login.1 = "wrong".to_owned();
        assert!(catch_unwind(AssertUnwindSafe(|| run(&scene))).is_err());
        assert_eq!(server.requests().len(), 3);
        assert_eq!(without_login(&server), 2);
    }

    /// Later than at the beginning, too, and whichever connection it is.
    #[test]
    fn a_real_server_that_refuses_the_login_later() {
        let (server, _, fingerprint) = server(Quirks::default());
        let scene = scene(&server, Some(fingerprint));
        let run = catch_unwind(AssertUnwindSafe(|| {
            let mut one = scene.target("", false);
            scene.run.first_look(&mut one);
            let mut stranger = Scene::new(&scene.folder, login(), scene.certificate.clone());
            stranger.login.1 = "wrong".to_owned();
            let count = |server: &Server| server.requests().len();
            scene.run.finish(&mut one, |one| {
                let other = stranger.target("", false).target;
                let mut other = scene.run.watch(other);
                assert!(other.look(Place::Database, &scene.run.person()).is_err());
                let before = count(&server);
                let both: [&mut dyn Target; 2] = [one, &mut other];
                for target in both {
                    let look = target.look(Place::Database, &scene.run.person());
                    assert!(look.is_err());
                }
                assert_eq!(count(&server), before);
                panic!("the end");
            });
        }));
        assert!(run.is_err());
        // Two of the first look, two of the stranger, and none to clean up.
        assert_eq!(server.requests().len(), 5);
    }

    /// Nothing at all is sent, neither to a server with another certificate nor if
    /// nobody has said which one is right.
    #[test]
    fn a_real_server_with_another_certificate() {
        let (server, _, _) = server(Quirks::default());
        for certificate in [None, Some("00".repeat(32)), Some("x".to_owned())] {
            let scene = scene(&server, certificate);
            assert!(catch_unwind(AssertUnwindSafe(|| run(&scene))).is_err());
        }
        assert!(server.requests().is_empty());
    }

    #[test]
    fn the_file_with_the_login() {
        let text = "# comment\nmachine other login a password b\n\
                    machine nas.local\n  login \"some body\"\n\tpassword \"a \\\"b\\\\\" port 1\n\
                    machine third password c login d\ndefault login e password f\n";
        let login = |host| login_in(text, host);
        let pair = |user: &str, password: &str| Some((user.to_owned(), password.to_owned()));
        assert_eq!(login("NAS.local"), pair("some body", "a \"b\\"));
        assert_eq!(login("other"), pair("a", "b"));
        assert_eq!(login("third"), pair("d", "c"));
        assert_eq!(login("unknown"), None);
        assert_eq!(login_in("machine a login b", "a"), None);
    }
}
