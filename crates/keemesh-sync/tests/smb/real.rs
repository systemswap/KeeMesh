//! The same calls against a real server (TEST-21).
//!
//! It is not part of the usual tests, because it needs a server:
//!
//! ```text
//! KEEMESH_SMB_SERVER=<host, or host:port> \
//! KEEMESH_SMB_SHARE=<name of the share> \
//! KEEMESH_SMB_FOLDER=<path of an existing folder in it> \
//! KEEMESH_SMB_LOGIN=<file with the lines "username = ", "password = ", "domain = "> \
//! cargo test -p keemesh-sync --test smb -- --ignored --exact \
//!     real::against_a_real_server --nocapture
//! ```
//!
//! What it does with files is in the module `support::real`, and also what
//! happens to them at the end.
//!
//! A run signs in four times, and once more for every time that the connection ends
//! by accident. The first login that is refused ends it. The content of the file with
//! the login is not shown, and neither is the address.

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    time::Duration,
};

use keemesh_sync::{
    setup::Patience,
    smb::{Address, Login, Smb, protection_of},
    target::{Control, Place, Target},
};

use crate::support::real::{Run, Watched, note, variable};

const SERVER: &str = "KEEMESH_SMB_SERVER";
const SHARE: &str = "KEEMESH_SMB_SHARE";
const FOLDER: &str = "KEEMESH_SMB_FOLDER";
const LOGIN: &str = "KEEMESH_SMB_LOGIN";

/// Where the test takes place.
struct Scene {
    server: String,
    share: String,
    folder: String,
    login: Box<dyn Fn() -> Login>,
    run: Run,
}

/// Reads the name and the password. Nothing of it gets into a message.
fn login() -> Login {
    let Ok(text) = std::fs::read_to_string(variable(LOGIN)) else {
        panic!("NOT RUN: the file with the login cannot be read");
    };
    let line = |name: &str| {
        let mut lines = text.lines().filter_map(|line| line.split_once('='));
        let line = lines.find(|(key, _)| key.trim().eq_ignore_ascii_case(name));
        line.map(|(_, value)| value.trim_start().to_owned())
    };
    let (Some(user), Some(password)) = (line("username"), line("password")) else {
        panic!("NOT RUN: the file has no line \"username = \" or \"password = \"");
    };
    let user = match line("domain") {
        Some(domain) if !domain.is_empty() => format!("{domain}\\{user}"),
        _ => user,
    };
    let login = Login::new(&user, password.into());
    login.expect("NOT RUN: the name of the user is none")
}

impl Scene {
    fn new(server: String, share: String, folder: &str, login: Box<dyn Fn() -> Login>) -> Self {
        Self {
            server,
            share,
            folder: folder.trim_matches(['/', '\\']).to_owned(),
            login,
            run: Run::new(true),
        }
    }

    fn address(&self, below: &str) -> Address {
        let database = self.run.database();
        let path = [&self.folder, below, &database];
        let path: Vec<&str> = path.into_iter().filter(|name| !name.is_empty()).collect();
        let address = Address::of_file(&self.server, &self.share, &path.join("\\"));
        address.expect("NOT RUN: the variables are no address")
    }

    /// The target in the folder of the test, or in one below it.
    fn target(&self, below: &str) -> Watched<'_, Smb> {
        let target = Smb::new(vec![self.address(below)], (self.login)()).unwrap();
        self.run.watch(target.with_direct_overwriting())
    }
}

#[test]
#[ignore = "NOT RUN: needs a server, see the module `real`"]
fn against_a_real_server() {
    let folder = variable(FOLDER);
    let (server, share) = (variable(SERVER), variable(SHARE));
    login();
    run(&Scene::new(server, share, &folder, Box::new(login)));
}

/// The test itself is right, it leaves nothing, and it signs in as often as it
/// says.
#[test]
fn against_the_server_of_the_other_tests() {
    use crate::server;

    let server = server::Server::new(server::Settings::default());
    let folder = format!("/{}/", server::FOLDER);
    let share = server::SHARE.to_owned();
    let mut scene = Scene::new(server.host(), share, &folder, Box::new(server::login));
    scene.run = scene.run.without_waiting();
    server
        .state()
        .disk
        .put(&server::path("of somebody else"), b"x");
    run(&scene);
    let state = server.state();
    assert_eq!(state.visits.len(), 4);
    assert_eq!(state.disk.files.len(), 1);
}

/// A refused login is the only one, and nothing is tried to clean up.
#[test]
fn a_real_server_that_refuses_the_login() {
    use crate::server;

    let server = server::Server::new(server::Settings {
        refuses_with: Some(crate::disk::status::LOGON_FAILURE),
        ..server::Settings::default()
    });
    let share = server::SHARE.to_owned();
    let login = Box::new(server::login);
    let scene = Scene::new(server.host(), share, server::FOLDER, login);
    assert!(catch_unwind(AssertUnwindSafe(|| run(&scene))).is_err());
    assert_eq!(server.state().visits.len(), 1);
}

fn run(scene: &Scene) {
    let steps = &scene.run;
    // Before anybody signs in.
    let protection = protection_of(&scene.address(""), Patience::default(), &steps.person());
    let protection = protection.unwrap();
    note(&format!("{protection:?}"));
    assert!(
        protection.is_current,
        "the version of the protocol is too old"
    );

    let mut one = scene.target("");
    steps.first_look(&mut one);
    steps.finish(&mut one, |one| {
        steps.files(one);
        steps.many_sizes(one);
        a_rest(steps, one);
        // The second login: the file is open at the server when the connection ends.
        // The new session ends the old one, so it can be deleted at once.
        steps.a_cancelled_write(one, 8);
        // The third one.
        steps.a_missing_folder(&mut scene.target(&steps.beside(" missing")));
        // The fourth one.
        steps.two_devices(one, &mut scene.target(""));
    });
}

/// The server is asked whether it is still there, and it is.
fn a_rest(steps: &Run, target: &mut dyn Target) {
    let person = steps.person();
    person.pause(Duration::from_secs(6));
    assert!(target.look(Place::Database, &person).unwrap().is_none());
    note("the session is still there after a rest");
}
