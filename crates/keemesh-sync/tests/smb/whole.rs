//! The whole procedure of a sync over SMB, with real databases of two devices
//! (SYNC-26, SYNC-29b, SYNC-33).

use std::{net::SocketAddr, time::SystemTime};

use keemesh_sync::{
    smb::{Address, Smb},
    status::Status,
    target::Target,
};
use smb2::types::Command;

use crate::{
    disk::{SECOND, status},
    server::{NAME, SHARE, Server, Settings as ServerSettings, login, path},
    support::{
        breaks::{self, Site},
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

/// A share whose clock goes on as it does for the user.
struct Share(Server);

impl Share {
    fn site(user: &User, settings: ServerSettings) -> Box<dyn Site> {
        let clock = Some(user.clone());
        let server = Server::with(settings, |disk| disk.clock = clock);
        Box::new(Self(server))
    }

    fn usual(user: &User) -> Box<dyn Site> {
        Self::site(user, ServerSettings::default())
    }

    /// The server does not notice the end of a connection, and the messages are
    /// only signed.
    fn slow_to_notice(user: &User) -> Box<dyn Site> {
        let settings = ServerSettings {
            is_slow_to_notice: true,
            encrypts: false,
            ..ServerSettings::default()
        };
        Self::site(user, settings)
    }
}

impl Site for Share {
    fn server(&self) -> SocketAddr {
        self.0.host().parse().unwrap()
    }

    fn target(&self, through: SocketAddr) -> Box<dyn Target + Send> {
        let address = Address::of_file(&through.to_string(), SHARE, &path(NAME)).unwrap();
        Box::new(Smb::new(vec![address], login()).unwrap())
    }

    fn checks_versions(&self) -> bool {
        false
    }

    fn database(&self) -> Option<Vec<u8>> {
        self.0.state().disk.get(&path(NAME)).map(<[u8]>::to_vec)
    }

    fn names(&self) -> Vec<String> {
        self.0.state().disk.files.keys().cloned().collect()
    }

    fn forget_everybody(&self) {
        let mut state = self.0.state();
        for session in state.sessions.clone() {
            state.end_session(session);
        }
    }

    fn refuse_logins(&self, refuses: bool) {
        self.0.state().settings.refuses_with = refuses.then_some(status::LOGON_FAILURE);
    }

    fn refused_logins(&self) -> usize {
        let state = self.0.state();
        state.visits.iter().filter(|visit| !visit.is_let_in).count()
    }
}

#[test]
fn a_sync_that_breaks_at_every_place() {
    breaks::at_every_place(Share::usual);
}

#[test]
fn a_sync_that_breaks_at_every_place_and_the_server_does_not_notice() {
    breaks::at_every_place(Share::slow_to_notice);
}

#[test]
fn connections_that_break_at_random() {
    breaks::at_random(&[Share::usual, Share::slow_to_notice]);
}

#[test]
#[ignore = "asks the name service of the system"]
fn a_name_that_nobody_knows() {
    let address = Address::of_file("nobody.invalid", SHARE, &path(NAME)).unwrap();
    breaks::without_a_name(&mut Smb::new(vec![address], login()).unwrap());
}
