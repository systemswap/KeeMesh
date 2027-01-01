//! A database on a WebDAV server as a target.
//!
//! This is the only module that knows HTTP. From outside, every call blocks; the
//! asynchronous library inside lives only as long as the call.
//!
//! # What this relies on
//!
//! * **Nothing is repeated.** Every request has its own connection and is sent
//!   once. If the answer to a change is missing, the caller learns that nobody
//!   knows what happened (SYNC-29b).
//! * **The login comes last.** It is only sent after the certificate was
//!   checked, and never to an address that the user has not entered:
//!   redirections are not followed at all (NET-15). After one refusal it is not
//!   sent again (NET-24).
//! * **Nothing is taken from an answer unchecked.** A name in a list only counts
//!   if its address lies directly in the folder, and an answer only if it is about
//!   the file that was asked for.
//!
//! # Conditions
//!
//! A server that does not know a condition is supposed to ignore it (RFC 9110,
//! section 13.1), and then a write goes through that should not. The answer
//! looks the same. Therefore a server only counts as one that checks versions if
//! this was tried out with files made for it, see [`WebDav::examine`].

mod address;
mod browser;
mod challenge;
mod date;
mod digest;
mod examine;
mod exchange;
mod files;
mod login;
mod multistatus;
mod outcome;
mod pipe;
mod server;
mod version;

use core::fmt;

pub use address::Address;
pub use browser::Browser;
pub use examine::Findings;
pub use login::Login;

use self::server::Server;
use crate::{
    connection::{Meter, Watch, block_on, dial},
    setup::{Patience, SetupProblem, common_name},
    target::{
        Capabilities, Condition, Control, Existing, Folder, Listing, Look, Place, Result, Target,
        TargetError,
    },
    tls::{self, Certificate, Trust},
};

/// One of the addresses under which a database can be reached (NET-03).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    /// The address of the database.
    pub address: Address,
    /// Which certificate the server has to have. For an address without
    /// encryption it is [`Trust::Authorities`] and means nothing.
    pub trust: Trust,
    /// Whether [`WebDav::examine`] has found that conditions are checked on this
    /// way. If nobody has tried it, this is `false`. It belongs to the address and
    /// not to the server, because something in between can remove a condition.
    pub checks_versions: bool,
    /// Whether the database may be written in its place. This is
    /// [`Findings::keeps_whole`], or `true` for a server that keeps more about a file
    /// than the file itself and would lose that with every new one in its place. It
    /// means something only together with [`Route::checks_versions`]. If nobody has
    /// tried it, this is `false`.
    pub writes_in_place: bool,
}

/// A database on a WebDAV server.
///
/// Its calls must not come from within an asynchronous runtime. They end with
/// [`TargetError::Refused`] there.
pub struct WebDav {
    name: String,
    server: Server,
}

impl WebDav {
    /// A target that can be reached through several addresses. They are tried in
    /// this order until there is a connection. That one is kept for as long as this
    /// value exists.
    ///
    /// Either all of them are encrypted or none is. Otherwise somebody on the way
    /// only had to block the encrypted ones to be told the password.
    ///
    /// Nothing is sent yet.
    ///
    /// # Errors
    ///
    /// Every [`SetupProblem`].
    pub fn new(
        routes: Vec<Route>,
        login: Option<Login>,
    ) -> core::result::Result<Self, SetupProblem> {
        let name = common_name(routes.iter().map(|route| route.address.file_name()))?;
        let mut encrypted = routes.iter().map(|route| route.address.is_encrypted());
        let first = encrypted.next();
        if encrypted.any(|other| Some(other) != first) {
            return Err(SetupProblem::MixedEncryption);
        }
        let is_wrong =
            |route: &Route| !route.address.is_encrypted() && route.trust != Trust::Authorities;
        if routes.iter().any(is_wrong) {
            return Err(SetupProblem::CertificateWithoutEncryption);
        }
        Ok(Self {
            name,
            server: Server::new(routes, login),
        })
    }

    /// The same target, but the password may go out in a form that everybody on the
    /// way can read. The user has to have agreed to that (NET-11). It means nothing
    /// for encrypted addresses.
    ///
    /// Without it, a call ends with [`TargetError::Unprotected`] before the login if
    /// the server wants that. A server can also be satisfied with a proof that the
    /// password is known.
    #[must_use]
    pub fn with_readable_password(mut self) -> Self {
        self.server.allows_readable_password = true;
        self
    }

    /// The same target, but it waits for another time.
    #[must_use]
    pub fn with_patience(mut self, patience: Patience) -> Self {
        self.server.patience = patience;
        self
    }
}

impl Target for WebDav {
    fn name(&self) -> &str {
        &self.name
    }

    /// As long as it is open through which address the server is reached, this
    /// is what is true for all of them.
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            checks_versions: self.server.routes().all(|route| route.checks_versions),
            writes_in_place: self.server.routes().all(|route| route.writes_in_place),
            is_writable: true,
            needs_extension: true,
        }
    }

    fn look(&mut self, place: Place<'_>, control: &dyn Control) -> Result<Option<Look>> {
        block_on(self.look_at(place.into(), control))
    }

    fn load(&mut self, place: Place<'_>, limit: u64, control: &dyn Control) -> Result<Vec<u8>> {
        block_on(self.load_from(place.into(), limit, control))
    }

    fn write(
        &mut self,
        place: Place<'_>,
        content: &[u8],
        condition: Condition<'_>,
        control: &dyn Control,
    ) -> Result<()> {
        if matches!(condition, Condition::IfVersion(_)) && !self.capabilities().checks_versions {
            return Err(TargetError::Refused);
        }
        block_on(self.write_to(place.into(), content, condition, control))
    }

    fn rename(
        &mut self,
        from: Place<'_>,
        to: Place<'_>,
        existing: Existing,
        control: &dyn Control,
    ) -> Result<()> {
        block_on(self.rename_to(from.into(), to.into(), existing, control))
    }

    fn delete(&mut self, place: Place<'_>, control: &dyn Control) -> Result<()> {
        block_on(self.delete_at(place.into(), control))
    }

    fn list(&mut self, folder: Folder, control: &dyn Control) -> Result<Listing> {
        match folder {
            Folder::OfDatabase => block_on(self.list_folder(control)),
        }
    }
}

/// `Debug` shows neither the address nor the login (SEC-43).
impl fmt::Debug for WebDav {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebDav").finish_non_exhaustive()
    }
}

/// Asks a server for its certificate, so that the user can confirm it (NET-13,
/// NET-14). Nothing but the start of an encrypted connection is sent.
///
/// # Errors
///
/// * [`TargetError::Certificate`] if the server has none that can be used, or not
///   the key for it,
/// * [`TargetError::Refused`] if the address is not encrypted or the server
///   speaks another language,
/// * [`TargetError::NotReachable`] and [`TargetError::Cancelled`].
pub fn certificate_of(
    address: &Address,
    patience: Patience,
    control: &dyn Control,
) -> Result<Certificate> {
    if !address.is_encrypted() {
        return Err(TargetError::Refused);
    }
    let server = address.server_name().ok_or(TargetError::Certificate)?;
    block_on(async {
        let meter = &Meter::default();
        let watch = Watch { control, meter };
        let dial = dial(address.host(), address.port(), meter);
        let line = watch.over(patience.connect, dial).await?;
        let certificate = tls::look_at_certificate(server, line);
        watch.over(patience.silence, certificate).await
    })
}

/// Asks a server whether it wants the password in a form that everybody on the way
/// can read, so that the user can be told before they agree (NET-11). Always `false`
/// for an encrypted address. No login is sent.
///
/// # Errors
///
/// * [`TargetError::Refused`] if something else than WebDAV answers or there is no
///   way to sign in that both sides know,
/// * the errors of the connection.
pub fn wants_readable_password(
    address: &Address,
    patience: Patience,
    control: &dyn Control,
) -> Result<bool> {
    let route = Route {
        address: address.clone(),
        trust: Trust::Authorities,
        checks_versions: false,
        writes_in_place: false,
    };
    let mut server = Server::new(vec![route], None);
    server.patience = patience;
    block_on(server.wants_readable_password(control))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(address: &str) -> Route {
        Route {
            address: Address::parse(address).unwrap(),
            trust: Trust::Authorities,
            checks_versions: false,
            writes_in_place: false,
        }
    }

    #[test]
    fn what_cannot_be_set_up() {
        let problem = |routes| WebDav::new(routes, None).err();
        assert_eq!(problem(vec![]), Some(SetupProblem::NoAddress));
        let (one, two) = (route("https://nas/a.kdbx"), route("https://other/b/a.kdbx"));
        assert_eq!(problem(vec![one.clone(), two]), None);
        let different = vec![one, route("https://nas/b.kdbx")];
        assert_eq!(problem(different), Some(SetupProblem::DifferentFiles));

        // Several addresses of one kind, or of both.
        let mixed = Some(SetupProblem::MixedEncryption);
        for (schemes, expected) in [
            (&["https", "https", "https"][..], None),
            (&["http", "http", "http"], None),
            (&["https", "http"], mixed),
            (&["http", "https"], mixed),
            (&["https", "https", "http"], mixed),
            (&["http", "https", "http"], mixed),
            (&["HTTPS", "https"], None),
            (&["https", "HTTP"], mixed),
        ] {
            let routes = schemes.iter().enumerate();
            let routes = routes.map(|(number, scheme)| route(&format!("{scheme}://n{number}/a")));
            assert_eq!(problem(routes.collect()), expected, "{schemes:?}");
        }

        let fingerprint = tls::CertificateFingerprint::parse(&"00".repeat(32)).unwrap();
        for (address, expected) in [
            ("https://nas/a.kdbx", None),
            (
                "http://nas/a.kdbx",
                Some(SetupProblem::CertificateWithoutEncryption),
            ),
        ] {
            let route = Route {
                trust: Trust::Exactly(fingerprint),
                ..route(address)
            };
            assert_eq!(problem(vec![route]), expected);
        }
    }

    /// Before the first answer the weakest address counts.
    #[test]
    fn a_target_checks_versions_if_every_way_to_it_does() {
        for (one, other) in [(true, true), (true, false), (false, true), (false, false)] {
            let mut routes = vec![route("https://nas/a.kdbx"), route("https://x/a.kdbx")];
            routes[0].checks_versions = one;
            routes[1].checks_versions = other;
            // The other ability does not depend on this one.
            routes[0].writes_in_place = other;
            routes[1].writes_in_place = true;
            let target = WebDav::new(routes, None).unwrap();
            assert_eq!(target.capabilities().checks_versions, one && other);
            assert_eq!(target.capabilities().writes_in_place, other);
            assert_eq!(target.name(), "a.kdbx");
        }
    }

    #[test]
    fn debug_output_shows_neither_address_nor_login() {
        let login = Login::new("somebody".to_owned(), "secret".to_owned().into()).unwrap();
        let routes = vec![route("https://nas/folder/a.kdbx")];
        let text = format!("{:?} {:?}", routes[0], login);
        let target = WebDav::new(routes, Some(login)).unwrap();
        let text = format!("{text} {target:?}");
        for hidden in ["somebody", "secret", "nas", "folder", "a.kdbx"] {
            assert!(!text.contains(hidden), "{text}");
        }
    }

    #[test]
    fn a_target_can_be_given_to_another_thread() {
        fn demand<T: Send>() {}
        demand::<WebDav>();
    }
}
