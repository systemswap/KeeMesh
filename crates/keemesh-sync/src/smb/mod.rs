//! A file in a network share as a sync target (NET-20 to NET-24).
//!
//! * [`Address`]: where the file is.
//! * [`Login`]: with which name and password.
//! * [`protection_of`]: what a server can do to protect a connection, before
//!   anybody signs in.
//! * [`Smb`]: the target.
//! * [`Browser`]: the shares and folders of a server, before there is a target.
//!
//! # What is certain
//!
//! * The version of the protocol is checked before the login. If it is too old,
//!   nothing goes out that has to do with the user (NET-20).
//! * Every message is signed, and encrypted if the server is able to do that
//!   (NET-21). A server that offers something less gets no further request.
//! * One call signs in once at most, and after a refused login no call does any
//!   more (NET-24). Nothing is ever repeated here or by the library.
//! * A connection on which a request has got no answer is not used again. It ends
//!   at once, and the next login names its session, so that the server ends that
//!   one as well before it lets the user in (SYNC-29b).
//! * Referrals to other servers and links to other places are not followed
//!   (NET-20a).
//!
//! # What is not
//!
//! SMB has no certificates. Nobody can tell before the login whether the server is
//! the right one (NET-22). A wrong one does not get the password, but something
//! with which it can try out passwords.
//!
//! # The library
//!
//! Only the low level of `smb2` is used: the connection, the login, and the form
//! of the messages. It writes addresses, names of shares and names of files to the
//! log of the program. The features that the manifest of this crate gives to `log`
//! leave these messages out of the program (SEC-43).

mod address;
mod browser;
mod clock;
mod directory;
mod files;
mod login;
mod names;
mod outcome;
mod purpose;
mod requests;
mod server;
mod session;
mod transport;

use core::fmt;

pub use address::Address;
pub use browser::Browser;
pub use login::Login;

use self::{server::Server, session::Greeting};
use crate::{
    address::Resource,
    connection::block_on,
    setup::{Patience, SetupProblem, common_name},
    target::{
        Capabilities, Condition, Control, Existing, Folder, Listing, Look, Place, Result, Target,
        TargetError,
    },
};

/// Without this, the library would write names and addresses to the log (SEC-43).
const _: () = assert!(matches!(log::STATIC_MAX_LEVEL, log::LevelFilter::Off));

/// So much of a file is read or written with one request.
///
/// On a slow connection this is still sent and answered in a reasonable time, and
/// on a fast one the time between two requests hardly counts.
const CHUNK: usize = 256 * 1024;

/// A file in a network share as a sync target.
///
/// `Debug` shows neither the address nor the login (SEC-43).
pub struct Smb {
    name: String,
    server: Server,
    overwrites_directly: bool,
}

impl Smb {
    /// `addresses` are the ways to one and the same file, the preferred one first
    /// (NET-03).
    ///
    /// # Errors
    ///
    /// [`SetupProblem::NoAddress`] and [`SetupProblem::DifferentFiles`].
    pub fn new(addresses: Vec<Address>, login: Login) -> core::result::Result<Self, SetupProblem> {
        let name = common_name(addresses.iter().map(Address::file_name))?;
        Ok(Self {
            name: name.to_owned(),
            server: Server::new(addresses, login),
            overwrites_directly: false,
        })
    }

    /// The same target, but it waits for another time.
    #[must_use]
    pub fn with_patience(mut self, patience: Patience) -> Self {
        self.server.patience = patience;
        self
    }

    /// The same target, but the connection may use a version of the protocol
    /// before 3.0. The user has to have confirmed that (NET-20): it is signed, but
    /// never encrypted.
    #[must_use]
    pub fn with_old_versions(mut self) -> Self {
        self.server.allows_old_versions = true;
        self
    }

    /// The same target, but the file may be written in place, because the server
    /// cannot rename files (SYNC-26b).
    #[must_use]
    pub fn with_direct_overwriting(mut self) -> Self {
        self.overwrites_directly = true;
        self
    }
}

impl Target for Smb {
    fn name(&self) -> &str {
        &self.name
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            checks_versions: false,
            writes_in_place: false,
            is_writable: true,
            needs_extension: false,
        }
    }

    fn look(&mut self, place: Place<'_>, control: &dyn Control) -> Result<Option<Look>> {
        let resource = resource(place)?;
        self.server.renew_clock(control);
        let look = async |files: &mut files::Files<'_>| files.look(resource).await;
        self.server.call(control, look)
    }

    fn load(&mut self, place: Place<'_>, limit: u64, control: &dyn Control) -> Result<Vec<u8>> {
        let resource = resource(place)?;
        let load = async |files: &mut files::Files<'_>| files.load(resource, limit).await;
        self.server.call(control, load)
    }

    fn write(
        &mut self,
        place: Place<'_>,
        content: &[u8],
        condition: Condition<'_>,
        control: &dyn Control,
    ) -> Result<()> {
        let resource = resource(place)?;
        let is_new = match condition {
            Condition::IfMissing => true,
            Condition::OverwriteUnseen if self.overwrites_directly => false,
            // The server cannot check a version, and nobody has allowed to
            // overwrite one that was not seen.
            Condition::IfVersion(_) | Condition::OverwriteUnseen => {
                return Err(TargetError::Refused);
            }
        };
        self.server.call(control, async |files| {
            if is_new {
                files.create(resource, content).await
            } else {
                files.overwrite(resource, content).await
            }
        })
    }

    fn rename(
        &mut self,
        from: Place<'_>,
        to: Place<'_>,
        existing: Existing,
        control: &dyn Control,
    ) -> Result<()> {
        let (from, to) = (resource(from)?, resource(to)?);
        let rename = async |files: &mut files::Files<'_>| files.rename(from, to, existing).await;
        self.server.call(control, rename)
    }

    fn delete(&mut self, place: Place<'_>, control: &dyn Control) -> Result<()> {
        let resource = resource(place)?;
        let delete = async |files: &mut files::Files<'_>| files.delete(resource).await;
        self.server.call(control, delete)
    }

    fn list(&mut self, folder: Folder, control: &dyn Control) -> Result<Listing> {
        match folder {
            Folder::OfDatabase => {
                self.server.renew_clock(control);
                let list = async |files: &mut files::Files<'_>| files.list().await;
                self.server.call(control, list)
            }
        }
    }
}

/// Refuses what is no name before anything is asked of the server.
fn resource(place: Place<'_>) -> Result<Resource<'_>> {
    match place {
        Place::Beside(name) if !names::is_name(name) => Err(TargetError::Refused),
        place => Ok(place.into()),
    }
}

impl fmt::Debug for Smb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Smb").finish_non_exhaustive()
    }
}

/// What a server can do to protect a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Protection {
    /// Whether it speaks version 3.0 of the protocol or a newer one. If not, the
    /// user has to agree to use an old one (NET-20).
    pub is_current: bool,
    /// Whether it can encrypt. If so, every connection to it is encrypted
    /// (NET-21). If not, others in the same network can read the names of files,
    /// but not what is in the database.
    pub encrypts: bool,
}

/// Asks a server how it can protect a connection, for the setup (NET-20).
///
/// Nobody signs in for that. It says nothing about who the server is (NET-22).
///
/// # Errors
///
/// * [`TargetError::Refused`] if something else than SMB answers,
/// * [`TargetError::NotReachable`] and [`TargetError::Cancelled`].
pub fn protection_of(
    address: &Address,
    patience: Patience,
    control: &dyn Control,
) -> Result<Protection> {
    block_on(async {
        let greeting = Greeting::with(address, patience, control).await?;
        Ok(Protection {
            is_current: greeting.is_current(),
            encrypts: greeting.encrypts(),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(text: &str) -> Address {
        Address::parse(text).unwrap()
    }

    fn login() -> Login {
        Login::new("somebody", "secret".to_owned().into()).unwrap()
    }

    #[test]
    fn what_cannot_be_set_up() {
        let problem = |addresses| Smb::new(addresses, login()).err();
        assert_eq!(problem(vec![]), Some(SetupProblem::NoAddress));
        let one = address(r"\\nas\x\a.kdbx");
        let other = address(r"\\10.0.0.1\y\folder\a.kdbx");
        assert_eq!(problem(vec![one.clone(), other]), None);
        let different = vec![one, address(r"\\nas\x\b.kdbx")];
        assert_eq!(problem(different), Some(SetupProblem::DifferentFiles));
    }

    #[test]
    fn debug_output_shows_neither_address_nor_login() {
        let target = Smb::new(vec![address(r"\\nas\share\a.kdbx")], login()).unwrap();
        assert_eq!(format!("{target:?}"), "Smb { .. }");
        assert_eq!(target.name(), "a.kdbx");
    }

    #[test]
    fn a_target_can_be_given_to_another_thread() {
        fn demand<T: Send>() {}
        demand::<Smb>();
    }
}
