//! A connection to a server and the login on it.

use std::time::Duration;

use smb2::{
    client::{Connection, NegotiatedParams, Tree, list_shares},
    msg::{echo::EchoRequest, tree_disconnect::TreeDisconnectRequest},
    pack::Pack,
    types::{Command, CreditCharge, Dialect, SessionId, TreeId, flags::Capabilities},
};

use super::{
    CHUNK,
    address::Address,
    clock::Clock,
    login::Login,
    outcome::{is_gone, of_error, of_login},
    transport::{self, Notes},
};
use crate::{
    connection::{Meter, Watch, dial},
    setup::Patience,
    target::{Control, Result, TargetError},
};

/// So many bytes can arrive during the login and for one request. A server that
/// only ever sends something else would keep a call going for ever otherwise.
const ROOM: usize = CHUNK + 64 * 1024;

/// The bytes that one credit pays for ([MS-SMB2], section 3.1.5.2).
const PER_CREDIT: usize = 64 * 1024;

/// The least that a server has to accept and to send at once. Every one can do
/// 16 times as much.
const LEAST: u32 = 4 * 1024;

/// A connection to a server on which nobody has signed in yet.
///
/// Up to here nothing was sent that says who asks. What the server is able to do
/// is known (NET-20).
pub(super) struct Greeting {
    connection: Connection,
    offer: NegotiatedParams,
    meter: Meter,
    notes: Notes,
    clock: Option<Clock>,
    silence: Duration,
}

impl Greeting {
    /// Connects to a server and agrees on the version of the protocol with it.
    ///
    /// # Errors
    ///
    /// * [`TargetError::NotReachable`] and [`TargetError::Cancelled`],
    /// * [`TargetError::Refused`] if something else than SMB answers.
    pub(super) async fn with(
        address: &Address,
        patience: Patience,
        control: &dyn Control,
    ) -> Result<Self> {
        let meter = Meter::default();
        let watch = Watch {
            control,
            meter: &meter,
        };
        let dial = dial(address.host(), address.port(), &meter);
        let line = watch.over(patience.connect, dial).await?;
        let (sender, receiver, notes) = transport::over(line, &meter);
        let host = match address.host() {
            Ok(number) => number.to_string(),
            Err(name) => name.to_owned(),
        };
        let mut connection = Connection::from_transport(Box::new(sender), Box::new(receiver), host);
        connection.set_compression_requested(false);
        // How long a server may take is decided here and not by the library. Its
        // own limits would end good connections that are slow.
        connection.set_response_timeout(None);
        connection.set_send_timeout(None);
        connection.set_keepalive(None);
        connection.set_stale_request_warning(None);
        connection.set_credit_wait_timeout(patience.silence.saturating_mul(2));

        meter.set_room(Some(ROOM));
        let agree = async {
            let agreed = connection.negotiate().await;
            agreed.map_err(|error| failure(&notes, of_error(&error)))
        };
        watch.over(patience.silence, agree).await?;
        let offer = connection.params().ok_or(TargetError::Refused)?;
        let sizes = [
            offer.max_read_size,
            offer.max_write_size,
            offer.max_transact_size,
        ];
        if sizes.into_iter().any(|size| size < LEAST) {
            return Err(TargetError::Refused);
        }
        let clock = notes.time();
        let clock = clock.and_then(|time| Clock::new(time, control.uptime()));
        Ok(Self {
            connection,
            offer,
            meter,
            notes,
            clock,
            silence: patience.silence,
        })
    }

    /// Whether the version of the protocol is 3.0 or newer (NET-20).
    pub(super) fn is_current(&self) -> bool {
        !matches!(self.offer.dialect, Dialect::Smb2_0_2 | Dialect::Smb2_1)
    }

    /// Whether the server can encrypt.
    pub(super) fn encrypts(&self) -> bool {
        self.offer.cipher.is_some()
    }

    /// Signs in once. `broken` is a session whose end the server may not have
    /// noticed. It ends it before it lets the user in, and nothing that was sent in
    /// it is carried out any more (SYNC-29b).
    ///
    /// Before anything is done with files, there has to be a
    /// [share](Session::enter).
    ///
    /// # Errors
    ///
    /// * [`TargetError::SignInRefused`]. This must not be tried again (NET-24),
    /// * [`TargetError::Unprotected`] if the messages would not be signed, or if
    ///   somebody has interfered with the start of the connection,
    /// * the errors of the connection.
    pub(super) async fn sign_in(
        self,
        login: &Login,
        broken: Option<SessionId>,
        control: &dyn Control,
    ) -> Result<Session> {
        let Self {
            mut connection,
            offer,
            meter,
            notes,
            clock,
            silence,
        } = self;
        let watch = Watch {
            control,
            meter: &meter,
        };
        // The library encrypts only if this is required (NET-21).
        connection.set_require_encryption(offer.cipher.is_some());
        if let Some(broken) = broken {
            connection.set_previous_session_id(broken);
        }
        meter.set_room(Some(ROOM));
        let work = async {
            let password = login.password.expose();
            let session =
                smb2::Session::setup(&mut connection, &login.user, password, &login.domain).await;
            let session = session.map_err(|error| failure(&notes, of_login(&error)))?;
            // A guest has no key to sign with. The library lets one in if the
            // user calls himself so.
            if !session.should_sign {
                return Err(TargetError::Unprotected);
            }
            Ok(())
        };
        watch.over(silence, work).await?;
        meter.set_done(true);
        Ok(Session {
            connection,
            share: None,
            limits: Limits::of(&offer),
            meter,
            notes,
            clock,
            silence,
            is_sound: true,
            used: control.uptime(),
        })
    }
}

/// How much fits into one request or answer.
#[derive(Debug, Clone, Copy)]
struct Limits {
    read: usize,
    write: usize,
    transact: usize,
}

impl Limits {
    fn of(offer: &NegotiatedParams) -> Self {
        // Without this ability one credit has to be enough for every request.
        let is_large = offer.capabilities.contains(Capabilities::LARGE_MTU);
        let most = if is_large { CHUNK } else { PER_CREDIT };
        let size = |size: u32| usize::try_from(size).map_or(most, |size| size.min(most));
        Self {
            read: size(offer.max_read_size),
            write: size(offer.max_write_size),
            transact: size(offer.max_transact_size).min(PER_CREDIT),
        }
    }
}

/// A connection on which the user has signed in.
pub(super) struct Session {
    connection: Connection,
    /// Where the files are that the requests are about.
    share: Option<Share>,
    limits: Limits,
    meter: Meter,
    notes: Notes,
    clock: Option<Clock>,
    silence: Duration,
    /// Whether every request has got its answer. If not, nobody knows what is
    /// still under way, and the connection is of no use any more.
    is_sound: bool,
    /// When the last answer has arrived, by [`Control::uptime`].
    used: Duration,
}

/// A share to which there is access.
struct Share {
    name: String,
    tree: TreeId,
}

/// The status and the content of an answer.
pub(super) struct Answer {
    pub(super) status: smb2::types::status::NtStatus,
    pub(super) content: smb2::Bytes,
}

impl Session {
    pub(super) fn id(&self) -> SessionId {
        self.connection.session_id()
    }

    pub(super) fn is_sound(&self) -> bool {
        self.is_sound
    }

    pub(super) fn clock(&self) -> Option<Clock> {
        self.clock
    }

    /// How long the connection has rested.
    pub(super) fn rest(&self, control: &dyn Control) -> Duration {
        control.uptime().saturating_sub(self.used)
    }

    /// The most that can be read at once now.
    pub(super) fn most_to_read(&self) -> usize {
        self.limits.read.min(self.paid())
    }

    /// The most that can be written at once now.
    pub(super) fn most_to_write(&self) -> usize {
        self.limits.write.min(self.paid())
    }

    /// The most that a list can have at once.
    pub(super) fn most_to_list(&self) -> usize {
        self.limits.transact
    }

    /// The server gives credits with every answer. If there are only a few, less
    /// is asked for at once instead of waiting for more: none would come.
    fn paid(&self) -> usize {
        let credits = usize::from(self.connection.credits()).max(1);
        credits.saturating_mul(PER_CREDIT)
    }

    /// Finds out whether the server is still there. Between two calls it can have
    /// ended the session, and the device can be in another network.
    ///
    /// # Errors
    ///
    /// * [`TargetError::Cancelled`],
    /// * others if it is not. The session is not [sound](Session::is_sound) then.
    pub(super) async fn demand_life(
        &mut self,
        limit: Duration,
        control: &dyn Control,
    ) -> Result<()> {
        let usual = core::mem::replace(&mut self.silence, limit);
        let answer = self.send(Command::Echo, &EchoRequest, 0, control).await;
        self.silence = usual;
        if !answer?.status.is_success() {
            self.is_sound = false;
            return Err(TargetError::NotReachable);
        }
        Ok(())
    }

    /// Sends a request that changes nothing, and waits for the answer. `size` is
    /// the number of bytes that are read or written.
    ///
    /// # Errors
    ///
    /// The errors of the connection, and [`TargetError::Refused`] if the answer
    /// belongs to something else. The session is not [sound](Session::is_sound)
    /// then. That the server refuses the request is an answer and no error.
    pub(super) async fn ask(
        &mut self,
        command: Command,
        request: &dyn Pack,
        size: usize,
        control: &dyn Control,
    ) -> Result<Answer> {
        self.send(command, request, size, control).await
    }

    /// Sends a request that changes something, and waits for the answer.
    ///
    /// # Errors
    ///
    /// * [`TargetError::Unknown`] if a part of the request may have been sent and
    ///   no answer came, whatever the reason (SYNC-29b). It is the same if the
    ///   answer is that the session is over: this can have happened while the
    ///   request was carried out,
    /// * as [`Session::ask`]. Nothing was sent then.
    pub(super) async fn change(
        &mut self,
        command: Command,
        request: &dyn Pack,
        size: usize,
        control: &dyn Control,
    ) -> Result<Answer> {
        // Every earlier request has its answer, so what begins to leave the device
        // from now on is this one.
        self.meter.set_begun(false);
        let answer = self.send(command, request, size, control).await;
        answer.map_err(|error| {
            if self.meter.has_begun() {
                TargetError::Unknown
            } else {
                error
            }
        })
    }

    async fn send(
        &mut self,
        command: Command,
        request: &dyn Pack,
        size: usize,
        control: &dyn Control,
    ) -> Result<Answer> {
        if !self.is_sound {
            return Err(TargetError::NotReachable);
        }
        self.is_sound = false;
        self.meter.set_done(false);
        self.meter.set_room(Some(ROOM));
        let charge = u16::try_from(size.div_ceil(PER_CREDIT)).unwrap_or(u16::MAX);
        let charge = CreditCharge(charge.max(1));
        // The echo asks whether the server is there, not the share.
        let share = self.share.as_ref().filter(|_| command != Command::Echo);
        let tree = share.map(|share| share.tree);
        let work = async {
            let answer = self
                .connection
                .execute_with_credits(command, request, tree, charge)
                .await;
            answer.map_err(|error| failure(&self.notes, of_error(&error)))
        };
        let watch = Watch {
            control,
            meter: &self.meter,
        };
        let answer = watch.over(self.silence, work).await?;
        if answer.header.command != command {
            return Err(TargetError::Refused);
        }
        if is_gone(answer.header.status) {
            return Err(TargetError::NotReachable);
        }
        self.is_sound = true;
        self.meter.set_done(true);
        self.used = control.uptime();
        Ok(Answer {
            status: answer.header.status,
            content: answer.body,
        })
    }

    /// Goes to a share. The one before it is left. Nobody signs in for that.
    ///
    /// # Errors
    ///
    /// * [`TargetError::NoFolder`] if there is no such share,
    /// * [`TargetError::NotAllowed`],
    /// * the errors of the connection.
    pub(super) async fn enter(&mut self, share: &str, control: &dyn Control) -> Result<()> {
        if self.share.as_ref().is_some_and(|own| own.name == share) {
            return Ok(());
        }
        if self.share.is_some() {
            let leave = TreeDisconnectRequest;
            self.ask(Command::TreeDisconnect, &leave, 0, control)
                .await?;
            self.share = None;
        }
        let tree = self.with_library(control, async |connection| {
            let tree = Tree::connect(connection, share).await?;
            // Every path is meant as it is, and no referral is asked for (NET-20a).
            connection.deregister_dfs_tree(tree.tree_id);
            Ok(tree.tree_id)
        });
        self.share = Some(Share {
            tree: tree.await?,
            name: share.to_owned(),
        });
        Ok(())
    }

    /// The names of the shares that a person is meant to see: no hidden ones, no
    /// printers and nothing that the server needs for itself.
    ///
    /// # Errors
    ///
    /// * [`TargetError::NotAllowed`] and others if the server does not tell them,
    /// * the errors of the connection.
    pub(super) async fn shares(&mut self, control: &dyn Control) -> Result<Vec<String>> {
        let shares = self.with_library(control, async |connection| list_shares(connection).await);
        Ok(shares.await?.into_iter().map(|share| share.name).collect())
    }

    /// Lets the library do something that takes several requests. Together they get
    /// as much [room](ROOM) as a single one.
    ///
    /// If the server refuses it, the session is still [sound](Session::is_sound).
    async fn with_library<T>(
        &mut self,
        control: &dyn Control,
        work: impl AsyncFnOnce(&mut Connection) -> smb2::Result<T>,
    ) -> Result<T> {
        if !self.is_sound {
            return Err(TargetError::NotReachable);
        }
        self.is_sound = false;
        self.meter.set_done(false);
        self.meter.set_room(Some(ROOM));
        let work = async {
            let done = work(&mut self.connection).await;
            done.map_err(|error| failure(&self.notes, of_error(&error)))
        };
        let watch = Watch {
            control,
            meter: &self.meter,
        };
        let done = watch.over(self.silence, work).await;
        let is_answer = match &done {
            Ok(_) => true,
            Err(error) => matches!(
                error,
                TargetError::NotAllowed | TargetError::NoFolder | TargetError::Missing
            ),
        };
        if is_answer {
            self.is_sound = true;
            self.meter.set_done(true);
            self.used = control.uptime();
        }
        done
    }

    /// Gives the connection up, because an answer makes no sense or a file stays
    /// open at the server.
    pub(super) fn give_up(&mut self) {
        self.is_sound = false;
        self.meter.set_done(false);
    }
}

/// The library only says that the connection has ended if a message was not
/// taken.
fn failure(notes: &Notes, error: TargetError) -> TargetError {
    if error == TargetError::NotReachable && notes.is_garbled() {
        return TargetError::Refused;
    }
    error
}
