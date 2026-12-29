//! The way to a server that is ready for requests: which address, one login for a
//! call at most, and what becomes of a session afterwards.

use std::time::Duration;

use smb2::types::SessionId;

use super::{
    address::Address,
    files::Files,
    login::Login,
    session::{Greeting, Session},
};
use crate::{
    connection::Engine,
    setup::Patience,
    target::{Control, Result, TargetError},
    ways::{Failure, Ways},
};

/// After a rest of this length the server is asked whether it is still there,
/// before anything depends on it.
///
/// Within one sync the calls follow each other at once, except when a key is
/// derived in between.
const RESTED: Duration = Duration::from_secs(5);

/// So long the server may take for this answer. It needs no disk for it, and
/// without the answer there is a new session.
const SIGN_OF_LIFE: Duration = Duration::from_secs(3);

/// A server with everything that is needed to ask it something.
pub(super) struct Server {
    addresses: Ways<Address>,
    login: Login,
    /// Whether the server has refused the login. It is not asked again then
    /// (NET-24).
    is_refused: bool,
    live: Option<Live>,
    /// The session before this one, if it did not end in the usual way. The server
    /// may not have noticed that it is over.
    broken: Option<SessionId>,
    /// Whether a session is of use only if it is in the share of its address.
    needs_share: bool,
    pub(super) allows_old_versions: bool,
    pub(super) patience: Patience,
}

/// A session, and what the work of the library for it runs in. That work stands
/// still between two calls.
struct Live {
    session: Session,
    engine: Engine,
}

impl Server {
    /// `addresses` are all addresses, the preferred one first.
    pub(super) fn new(addresses: Vec<Address>, login: Login) -> Self {
        Self {
            addresses: Ways::new(addresses),
            login,
            is_refused: false,
            live: None,
            broken: None,
            needs_share: true,
            allows_old_versions: false,
            patience: Patience::default(),
        }
    }

    /// The same server, but a new session is in no share yet. The share of the
    /// address does not count.
    pub(super) fn without_share(mut self) -> Self {
        self.needs_share = false;
        self
    }

    /// Does something with the files at the server. If there is no session, or if
    /// the last one is over, this signs in first, once.
    ///
    /// # Errors
    ///
    /// Those of the work, of the connection and of the login.
    pub(super) fn call<T>(
        &mut self,
        control: &dyn Control,
        work: impl AsyncFnOnce(&mut Files<'_>) -> Result<T>,
    ) -> Result<T> {
        if self.is_refused {
            return Err(TargetError::SignInRefused);
        }
        self.wake(control)?;
        let mut live = match self.live.take() {
            Some(live) => live,
            None => self.connect(control)?,
        };
        let mut files = Files {
            session: &mut live.session,
            address: self.addresses.chosen()?,
            control,
        };
        let result = live.engine.run(work(&mut files));
        self.keep(live);
        result
    }

    /// Ends a session whose server has told its time too long ago. It tells it
    /// again to the next one.
    ///
    /// A file that was on its way for a quarter of an hour would have no age
    /// otherwise, and it would have to be loaded once more to prove what it is
    /// (SYNC-10).
    pub(super) fn renew_clock(&mut self, control: &dyn Control) {
        let is_outdated = |live: &mut Live| {
            let clock = live.session.clock();
            clock.is_some_and(|clock| clock.is_outdated(control.uptime()))
        };
        if let Some(live) = self.live.take_if(is_outdated) {
            // It ends in the usual way, since nothing is under way in it. The
            // server may still be slow to notice.
            self.broken = Some(live.session.id());
        }
    }

    /// Makes sure that a session that has rested is still one.
    fn wake(&mut self, control: &dyn Control) -> Result<()> {
        let is_rested = |live: &mut Live| live.session.rest(control) >= RESTED;
        let Some(mut live) = self.live.take_if(is_rested) else {
            return Ok(());
        };
        let limit = SIGN_OF_LIFE.min(self.patience.connect);
        let life = live.engine.run(live.session.demand_life(limit, control));
        self.keep(live);
        match life {
            Err(TargetError::Cancelled) => Err(TargetError::Cancelled),
            // Nothing was asked of the server yet, so a new session is as good.
            _ => Ok(()),
        }
    }

    /// Keeps a session for the next call, or remembers that it is broken. Its
    /// connection ends at once then, and what the system has not sent of it yet is
    /// thrown away.
    fn keep(&mut self, live: Live) {
        if live.session.is_sound() {
            self.live = Some(live);
        } else {
            self.broken = Some(live.session.id());
        }
    }

    /// Connects through the first address that works (NET-03), and signs in there.
    ///
    /// An address can lead to another device when the user is in another network.
    /// SMB has no means to find that out before the login (NET-22). But the login
    /// happens at one of them only: whatever comes of it, no other one is tried.
    fn connect(&mut self, control: &dyn Control) -> Result<Live> {
        let mut failure = Failure::new();
        for (number, connect) in self.addresses.attempts(self.patience.connect) {
            if failure.is_final(number) {
                continue;
            }
            let address = &*self.addresses.get(number)?;
            let engine = Engine::new()?;
            let patience = Patience {
                connect,
                ..self.patience
            };
            let greeting = engine.run(Greeting::with(address, patience, control));
            let greeting = greeting.and_then(|greeting| {
                let is_right = greeting.is_current() || self.allows_old_versions;
                is_right.then_some(greeting).ok_or(TargetError::Unprotected)
            });
            let greeting = match greeting {
                Ok(greeting) => greeting,
                Err(error) => {
                    failure.add(number, error)?;
                    continue;
                }
            };
            self.addresses.choose(number);
            let session = greeting.sign_in(&self.login, self.broken, control);
            let session = engine.run(session);
            self.is_refused = matches!(session, Err(TargetError::SignInRefused));
            let mut session = session?;
            if self.needs_share {
                let share = self.addresses.chosen()?.share();
                engine.run(session.enter(share, control))?;
            }
            self.broken = None;
            return Ok(Live { session, engine });
        }
        Err(failure.gravest())
    }
}
