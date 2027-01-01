//! Whole syncs of several devices whose connections break (SYNC-05, SYNC-07,
//! SYNC-28, SYNC-29b, NET-24), for every protocol.
//!
//! Whatever happens and wherever, this always holds:
//!
//! * the file at the server is a whole database, at every moment. If that is up to the
//!   server and it does not care, it is at least a part of one that a device here has
//!   sent, and the next sync of this device puts it right without a question,
//! * no device loses anything, and neither does the server, unless another device
//!   writes in the short time that nobody can guard without versions,
//! * the next sync brings both together,
//! * after a refused login there is no second attempt,
//! * no temporary file stays for ever.
//!
//! The server is one of the tests. That a real one does the same is not shown here.

use std::{
    net::SocketAddr,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

use keemesh_sync::{status::Status, target::Target};

use super::{
    control::User,
    device::{Device, empty},
    play::{Play, REFUSED, Result},
    plays::{Ended, play_all, seeds},
    rng::Rng,
    wire::{Break, Direction, Part, Place},
};

/// A server with one database, whatever its protocol is.
pub(crate) trait Site: Send + Sync {
    /// Where it waits for connections.
    fn server(&self) -> SocketAddr;

    /// A new target for the database, which finds the server at this address.
    fn target(&self, through: SocketAddr) -> Box<dyn Target + Send>;

    /// Whether the server itself checks in one step with every write that nobody
    /// else has written.
    fn checks_versions(&self) -> bool;

    /// Whether the database can be half for a while, until the device that has sent it
    /// puts it right.
    fn can_be_half(&self) -> bool {
        false
    }

    /// The content of the database, if it is there.
    fn database(&self) -> Option<Vec<u8>>;

    /// The names of all files.
    fn names(&self) -> Vec<String>;

    /// Forgets who is signed in and what they have open.
    fn forget_everybody(&self);

    /// Refuses every login from now on, or no one any more.
    fn refuse_logins(&self, refuses: bool);

    /// The logins that it has refused, one after the other. For each of them the
    /// port from which it came: a server can take its time with a request whose
    /// device has gone, and another device is there then.
    fn refused_logins(&self) -> Vec<u16>;
}

/// Makes a server whose time goes on as it does for the user.
pub(crate) type Make = fn(&User) -> Box<dyn Site>;

/// When a late request arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Arrival {
    AtOnce,
    AfterTheNextSync,
    AfterAnotherDevice,
}

/// One of the syncs with a break.
#[derive(Debug, Clone, Copy)]
struct Case {
    /// Whether the file is new at the server.
    is_new: bool,
    place: Place,
    event: Break,
    arrival: Arrival,
}

impl Case {
    fn play(self, make: Make) -> Ended {
        let mut play = Play::new(make, 2);
        play.trace.push(format!("{self:?}"));
        let result = self.go(&mut play);
        play.end(result)
    }

    fn go(self, play: &mut Play) -> Result<()> {
        if !self.is_new {
            play.enter(0);
            play.sync(0, None, 1)?;
        }
        play.enter(0);
        play.enter(1);
        play.sync(1, Some((self.place, self.event)), 0)?;
        if play.parties[1].wire.is_planned() {
            // Nothing happens there. The others are of interest.
            return Ok(());
        }
        if self.arrival == Arrival::AtOnce {
            play.deliver()?;
        }
        // So long the app waits before it tries again (SYNC-08).
        play.user.wait(Duration::from_secs(30));
        let next = play.sync(1, None, 0)?;
        let is_locked = self.event == Break::Locked && next == REFUSED;
        if next != Status::Synced && !is_locked {
            return Err(format!("the next sync ends with {next:?}"));
        }
        if self.arrival == Arrival::AfterTheNextSync {
            play.deliver()?;
        }
        play.demand_whole()?;
        play.enter(0);
        play.sync(0, None, 1)?;
        if self.arrival == Arrival::AfterAnotherDevice {
            play.deliver()?;
        }
        play.rest()
    }
}

/// The sync of a second device breaks at every place, one after the other: before
/// and after every piece of bytes in both directions, and in its middle.
///
/// With `KEEMESH_ALL_BREAKS` everything that can happen does so at every place.
/// Usually these are only some of the cases, spread over all places. The system
/// remembers every connection for some minutes, and a long run has so many that no
/// other program would get a new one. It needs a network of its own, for example
/// with `unshare -r -n`.
pub(crate) fn at_every_place(make: Make) {
    let mut cases = Vec::new();
    for is_new in [false, true] {
        let mut play = Play::new(make, 2);
        if !is_new {
            play.enter(0);
            play.sync(0, None, 1).unwrap();
        }
        play.enter(1);
        assert_eq!(play.sync(1, None, 0), Ok(Status::Synced));
        let [to_server, to_device] = play.parties[1].wire.pieces();
        assert!(to_server > 5 && to_device > 5, "{to_server} {to_device}");
        for (direction, count) in [
            (Direction::ToServer, to_server),
            (Direction::ToDevice, to_device),
        ] {
            for piece in 0..count {
                for part in [Part::Nothing, Part::Half, Part::All] {
                    let place = Place {
                        direction,
                        piece,
                        part,
                    };
                    cases.extend(all_events().map(|(event, arrival)| Case {
                        is_new,
                        place,
                        event,
                        arrival,
                    }));
                }
            }
        }
    }
    if std::env::var_os("KEEMESH_ALL_BREAKS").is_none() {
        let mut step = cases.len().div_ceil(30);
        // Meets everything that happens, and every part of a piece.
        while step.is_multiple_of(3) || step.is_multiple_of(11) {
            step += 1;
        }
        cases = cases.into_iter().step_by(step).collect();
    }
    let reached = AtomicUsize::new(0);
    play_all(0..cases.len().try_into().unwrap(), |number| {
        let case = cases[usize::try_from(number).unwrap()];
        let ended = case.play(make);
        let was_reached = ended.trace.iter().any(|it| it.contains("reached: true"));
        reached.fetch_add(usize::from(was_reached), Ordering::Relaxed);
        ended
    });
    let reached = reached.into_inner();
    println!("{} syncs, {reached} of them with a break", cases.len());
    // How the bytes are divided is up to the system.
    assert!(reached * 4 > cases.len() * 3);
}

fn all_events() -> impl Iterator<Item = (Break, Arrival)> {
    Break::ALL.into_iter().flat_map(|event| {
        let arrivals = [
            Arrival::AtOnce,
            Arrival::AfterTheNextSync,
            Arrival::AfterAnotherDevice,
        ];
        let count = if event == Break::Late { 3 } else { 1 };
        arrivals.into_iter().take(count).map(move |it| (event, it))
    })
}

/// Several devices do what they like, one after the other, and every second sync
/// breaks somewhere. Usually these are a few plays. The variable
/// `KEEMESH_BREAK_SEEDS` chooses more, and `KEEMESH_FIRST_SEED` others. A long run
/// needs a network of its own, like [`at_every_place`].
pub(crate) fn at_random(makes: &'static [Make]) {
    play_all(seeds("KEEMESH_BREAK_SEEDS", 12), |seed| {
        let mut rng = Rng::new(seed);
        let count = 2 + rng.below(2);
        let mut play = Play::new(rng.one_of(makes), count);
        let result = live(&mut play, &mut rng).and_then(|()| play.rest());
        play.end(result)
    });
}

fn live(play: &mut Play, rng: &mut Rng) -> Result<()> {
    let count = play.parties.len();
    for _ in 0..6 + rng.below(12) {
        let one = rng.below(count);
        let other = (one + 1 + rng.below(count - 1)) % count;
        match rng.below(20) {
            0..5 => play.enter(one),
            5..10 => drop(play.sync(one, None, other)?),
            10..16 => {
                if rng.below(3) > 0 {
                    play.enter(one);
                }
                if rng.below(3) > 0 {
                    play.enter(other);
                }
                let place = Place {
                    direction: rng.one_of(&[Direction::ToServer, Direction::ToDevice]),
                    // Most syncs over SMB have more pieces than those over HTTP.
                    piece: rng.one_of(&[8, 25, 80]),
                    part: rng.one_of(&[Part::Nothing, Part::Half, Part::All]),
                };
                let place = Place {
                    piece: rng.below(place.piece),
                    ..place
                };
                let event = rng.one_of(&Break::ALL);
                drop(play.sync(one, Some((place, event)), other)?);
            }
            16 => play.deliver()?,
            17 => play.renew_target(one),
            18 => {
                let seconds = rng.one_of(&[1, 4, 60, 700, 100_000]);
                play.user.wait(Duration::from_secs(seconds));
                play.trace.push(format!("{seconds} seconds pass"));
            }
            _ => {
                let refuses = rng.below(3) == 0;
                play.witness.site.refuse_logins(refuses);
                play.trace.push(format!("the password is wrong: {refuses}"));
            }
        }
    }
    Ok(())
}

/// The name service does not know the server. That is like a server that is not
/// there, and nothing at the device changes.
///
/// The address has a name that nobody can have. The test asks the name service of
/// the system for it, so it only runs when somebody wants it to.
pub(crate) fn without_a_name(target: &mut dyn Target) {
    let user = User::new();
    let mut device = Device::new(empty());
    device.enter("from this device");
    for _ in 0..2 {
        assert_eq!(device.sync(target, &user), (Status::NotReachable, false));
        assert_eq!(device.titles(), ["from this device"]);
    }
}
