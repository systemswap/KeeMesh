//! The whole procedure of a sync over SMB, with real databases of two devices
//! (SYNC-26, SYNC-29b, SYNC-33).

use std::time::SystemTime;

use keemesh_sync::status::Status;
use smb2::types::Command;

use crate::{
    disk::SECOND,
    server::{NAME, Server, Settings as ServerSettings, path},
    support::{
        control::User,
        device::{Device, empty, titles_in},
    },
};

/// An empty folder on a server whose clock is right.
fn server() -> Server {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let steps = now.unwrap().as_secs() * SECOND;
    Server::with(ServerSettings::default(), |disk| {
        disk.now = 116_444_736_000_000_000 + steps;
    })
}

fn titles_at(server: &Server) -> Vec<String> {
    titles_in(server.state().disk.get(&path(NAME)).unwrap())
}

#[test]
fn two_devices_and_one_share() {
    let server = server();
    let user = User::new();
    let mut one = Device::new(empty());
    let mut other = one.other();
    one.enter("from the first device");
    let (mut to_one, mut to_other) = (server.target(), server.target());
    let synced = |has_written| (Status::Synced, has_written);

    assert_eq!(one.sync(&mut to_one, &user), synced(true));
    assert_eq!(titles_at(&server), one.titles());
    other.enter("from the second device");
    assert_eq!(other.sync(&mut to_other, &user), synced(true));
    assert_eq!(one.sync(&mut to_one, &user), synced(false));
    assert_eq!(
        one.titles(),
        ["from the first device", "from the second device"]
    );
    assert_eq!(one.titles(), other.titles());
    assert_eq!(titles_at(&server), one.titles());

    // Nothing else is in the folder, and nobody has it open.
    let state = server.state();
    assert_eq!(state.disk.files.len(), 1);
    assert!(!state.disk.is_in_use());
    assert_eq!(state.visits.len(), 2);
}

/// If nothing has changed, a look is enough (SYNC-10).
#[test]
fn nothing_is_loaded_if_nothing_is_new() {
    let server = server();
    let user = User::new();
    let mut device = Device::new(empty());
    let mut target = server.target();
    device.sync(&mut target, &user);
    user.wait(std::time::Duration::from_secs(4));
    device.sync(&mut target, &user);
    let count = server.count(Command::Read);
    for _ in 0..3 {
        assert_eq!(device.sync(&mut target, &user), (Status::Synced, false));
    }
    assert_eq!(server.count(Command::Read), count);
}
