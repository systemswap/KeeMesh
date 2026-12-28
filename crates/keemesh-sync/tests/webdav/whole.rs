//! The whole procedure of a sync over HTTP, with real databases of several devices
//! (SYNC-26, SYNC-29b, SYNC-33).

use keemesh_sync::{
    status::{Problem, Status},
    target::TargetError,
    tls::Trust,
    webdav::Route,
};

use crate::{
    disk::{Disk, Quirks, Versions, serve},
    support::{
        control::User,
        device::{Device, empty, titles_in},
    },
};

const DATABASE: &str = "a b.kdbx";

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
