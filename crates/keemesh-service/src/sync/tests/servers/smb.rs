//! The same over SMB.

use super::*;
use crate::testing::smb::{
    disk::{SECOND, status},
    server::{FOLDER, NAME, PASSWORD as LOGIN, SHARE, Server, Settings, USER, path},
};

fn begin(server: &Server, expected: Expected) -> ServerSetup {
    let entry = ServerEntry {
        address: format!("smb://{}/{SHARE}", server.host()),
        path: format!("{FOLDER}/{NAME}"),
        user: USER.to_owned(),
        ..ServerEntry::default()
    };
    entry.read(ServerKind::Smb, expected).unwrap()
}

/// The server has the right time.
fn right_time(server: &Server) {
    let passed = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let since_1601 = 11_644_473_600 + passed.unwrap().as_secs();
    server.state().disk.now = since_1601 * SECOND;
}

#[test]
fn a_share_is_set_up_and_a_refused_login_is_sent_once() {
    let home = Home::new();
    let server = Server::new(Settings::default());
    right_time(&server);
    let control = JobControl::default();
    let mut one = home.device("first");
    let mut setup = begin(&server, Expected::Nothing);
    assert_eq!(setup.look(&control).unwrap(), []);
    let refused = setup.sign_in(&secret("wrong"), &control).unwrap_err();
    assert_eq!(refused.code(), "target-sign-in-refused");
    assert_eq!(server.state().visits.len(), 1);
    assert!(setup.finish().is_none());
    assert_eq!(setup.sign_in(&secret(LOGIN), &control), Ok(None));
    use_place(&mut one, setup.finish().unwrap(), LOGIN);
    one.enter("from one");
    one.sync_well();
    assert!(server.state().disk.get(&path(NAME)).is_some());
    home.restart(&mut one);
    one.enter("again");
    one.sync_well();

    let mut setup = begin(&server, Expected::Database);
    set_up(&mut setup, LOGIN);
    assert!(setup.content().is_some());

    server.state().settings.refuses_with = Some(status::LOGON_FAILURE);
    let before = server.state().visits.len();
    one.enter("late");
    for _ in 0..3 {
        assert_eq!(codes(&one.sync()), ["target-sign-in-refused"]);
    }
    assert_eq!(server.state().visits.len(), before + 1);
}

#[test]
fn an_old_version_needs_the_consent_of_the_user() {
    let home = Home::new();
    let settings = Settings {
        dialect: smb2::types::Dialect::Smb2_1,
        encrypts: false,
        ..Settings::default()
    };
    let server = Server::new(settings);
    right_time(&server);
    let control = JobControl::default();
    let mut setup = begin(&server, Expected::Nothing);
    assert_eq!(setup.look(&control).unwrap(), [Concern::OldVersion]);
    let refused = setup.sign_in(&secret(LOGIN), &control).unwrap_err();
    assert_eq!(refused.code(), "target-unprotected");
    assert_eq!(server.state().visits.len(), 0);
    setup.agree(&Concern::OldVersion);
    assert_eq!(setup.sign_in(&secret(LOGIN), &control), Ok(None));
    let mut one = home.device("first");
    use_place(&mut one, setup.finish().unwrap(), LOGIN);
    one.sync_well();
}
