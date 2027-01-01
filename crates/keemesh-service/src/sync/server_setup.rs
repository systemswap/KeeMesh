//! The setup of a central file on a server, step by step (9.4).
//!
//! 1. [`ServerEntry::read`](super::ServerEntry::read) reads what the user has
//!    typed.
//! 2. [`ServerSetup::look`] looks at the connection. No login is sent. It says what
//!    the user has to agree to.
//! 3. [`ServerSetup::agree`] notes that, for each point alone.
//! 4. [`ServerSetup::browse`] shows the folders of the server, and
//!    [`ServerSetup::choose`] takes the file that the user has found. A path can
//!    also be typed, see [`ServerSetup::choose_typed`]. This step is not needed if
//!    the entry has a path already.
//! 5. [`ServerSetup::sign_in`] signs in, finds the file and tries out what the
//!    server can do. After the first refusal nothing more is sent (NET-24).
//! 6. [`ServerSetup::finish`] gives the place for the configuration.
//!
//! Every step can be cancelled, and the whole can be dropped at any time. Nothing
//! is stored before the end. What was not agreed to makes the login fail before it
//! is sent, so no step can be left out.

mod choice;

use core::fmt;
use std::time::Duration;

use keemesh_core::{
    kdbx::{Limits, LockedFile},
    secret::SecretText,
};
use keemesh_sync::{
    setup::Patience,
    smb,
    target::{Control, Place, Target, TargetError},
    tls::{Certificate, CertificateFingerprint, Trust},
    webdav,
};

use super::{
    Addresses, CheckedPlace, Expected, ServerEntry, ServerPlace, TargetPlace, server::NoAccess,
};
use crate::{JobControl, error::Error};

/// So long another address may take if one has answered already. It is usually one
/// for another network.
const FOR_ANOTHER: Duration = Duration::from_secs(5);

/// A file in the folder that a server has for a user.
#[derive(Debug, Clone)]
pub(super) struct UserFolder {
    pub(super) file: webdav::Address,
    /// A file right in the folder of the user. It need not exist: the question is
    /// whether its folder does.
    pub(super) probe: webdav::Address,
}

/// Something to which the user has to agree before the setup goes on.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Concern {
    /// No authority has issued the certificate of the server for this address
    /// (NET-13).
    Certificate {
        /// The number of the address.
        address: usize,
        /// What the server has shown. It has proven that it has the key for it.
        certificate: Box<Certificate>,
    },
    /// The connection is not encrypted (NET-11).
    Unencrypted {
        /// Whether everybody on the way can also read the password. If not, a
        /// server that wants it later gets nothing.
        reads_password: bool,
    },
    /// The server speaks only a version of SMB before 3.0 (NET-20).
    OldVersion,
    /// The server cannot put a new file in the place of the old one. The file has to
    /// be overwritten, and is damaged if the connection breaks in that moment
    /// (SYNC-26b).
    OverwritesDirectly,
}

/// Why the setup cannot go on. Nothing was stored.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SetupError {
    /// The server refuses or does not answer.
    Server(TargetError),
    /// There is already a file where a new one was to be.
    Exists,
    /// There is no file with this name.
    Missing,
    /// The server has no folder for this user (NET-18).
    NoUserFolder,
    /// The file is no database that this program can open.
    Database(Error),
}

impl SetupError {
    /// A stable name for the user interface to translate (ARC-06).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Server(error) => error.code(),
            Self::Exists => "setup-exists",
            Self::Missing => "setup-missing",
            Self::NoUserFolder => "setup-no-user-folder",
            Self::Database(error) => error.code(),
        }
    }
}

impl From<TargetError> for SetupError {
    fn from(error: TargetError) -> Self {
        Self::Server(error)
    }
}

type Result<T> = core::result::Result<T, SetupError>;

/// A setup that has begun. `Debug` shows no address, no user and no content.
#[derive(Clone)]
pub struct ServerSetup {
    /// What the user has typed.
    entry: ServerEntry,
    place: ServerPlace,
    /// For Nextcloud and ownCloud: the paths that are tried, each for every
    /// address.
    folders: Vec<Vec<UserFolder>>,
    /// What is expected at the place of the file. `None` as long as nobody has
    /// chosen one.
    expected: Option<Expected>,
    /// The numbers of the addresses that have answered.
    reached: Vec<usize>,
    overwrites_directly: bool,
    has_signed_in: bool,
    /// The database that was there.
    content: Option<Vec<u8>>,
}

impl fmt::Debug for ServerSetup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerSetup").finish_non_exhaustive()
    }
}

impl ServerSetup {
    pub(super) fn new(
        entry: ServerEntry,
        place: ServerPlace,
        folders: Vec<Vec<UserFolder>>,
        expected: Option<Expected>,
    ) -> Self {
        Self {
            entry,
            place,
            folders,
            expected,
            reached: Vec::new(),
            overwrites_directly: false,
            has_signed_in: false,
            content: None,
        }
    }

    /// The place as far as it is known.
    #[must_use]
    pub fn place(&self) -> &ServerPlace {
        &self.place
    }

    /// Looks at the connection to every address. Nobody signs in for that. Returns
    /// what the user has to agree to.
    ///
    /// An address that does not answer is no obstacle if another one does. It is
    /// often one for another network.
    ///
    /// Needs a thread of its own, like every step that asks the server.
    ///
    /// # Errors
    ///
    /// [`SetupError::Server`].
    pub fn look(&mut self, control: &JobControl) -> Result<Vec<Concern>> {
        self.reached.clear();
        let mut concerns = Vec::new();
        let mut reads_password = None;
        let mut is_old = false;
        let count = match &self.place.addresses {
            Addresses::WebDav(routes) => routes.len(),
            Addresses::Smb(addresses) => addresses.len(),
        };
        for number in 0..count {
            let patience = patience(self.reached.is_empty());
            let seen = match &mut self.place.addresses {
                Addresses::WebDav(routes) => {
                    let Some(route) = routes.get_mut(number) else {
                        break;
                    };
                    route.trust = Trust::Authorities;
                    if route.address.is_encrypted() {
                        let seen = webdav::certificate_of(&route.address, patience, control);
                        seen.map(|certificate| {
                            if !certificate.is_trusted {
                                concerns.push(Concern::Certificate {
                                    address: number,
                                    certificate: Box::new(certificate),
                                });
                            }
                        })
                    } else {
                        let wants =
                            webdav::wants_readable_password(&route.address, patience, control);
                        wants.map(|wants| {
                            reads_password = Some(reads_password.unwrap_or(false) || wants);
                        })
                    }
                }
                Addresses::Smb(addresses) => {
                    let Some(address) = addresses.get(number) else {
                        break;
                    };
                    let protection = smb::protection_of(address, patience, control);
                    protection.map(|protection| is_old |= !protection.is_current)
                }
            };
            match seen {
                Ok(()) => self.reached.push(number),
                Err(TargetError::NotReachable) => {}
                Err(error) => return Err(error.into()),
            }
        }
        if self.reached.is_empty() {
            return Err(TargetError::NotReachable.into());
        }
        if let Some(reads_password) = reads_password {
            concerns.push(Concern::Unencrypted { reads_password });
        }
        if is_old {
            concerns.push(Concern::OldVersion);
        }
        Ok(concerns)
    }

    /// The user has agreed to this.
    pub fn agree(&mut self, concern: &Concern) {
        match concern {
            Concern::Certificate {
                address,
                certificate,
            } => self.place.trust(*address, certificate.fingerprint),
            Concern::Unencrypted { reads_password } => {
                self.place.allows_unencrypted = true;
                self.place.allows_readable_password = *reads_password;
            }
            Concern::OldVersion => self.place.allows_old_versions = true,
            Concern::OverwritesDirectly => self.overwrites_directly = true,
        }
    }

    /// Signs in, looks for the file and finds out what the server can do. Returns
    /// what the user has to agree to before the end, if there is something.
    ///
    /// Over WebDAV two small files with names of their own are written beside the
    /// database for that and deleted again. One connection is ended on purpose while
    /// one of them arrives. The database itself is not touched.
    ///
    /// # Errors
    ///
    /// Every [`SetupError`]. After [`TargetError::SignInRefused`] nothing more was
    /// sent, and nothing may be sent before the user has corrected the entry. If
    /// nobody has chosen a file, it is [`SetupError::Missing`], and nothing is sent.
    pub fn sign_in(
        &mut self,
        password: &SecretText,
        control: &JobControl,
    ) -> Result<Option<Concern>> {
        self.has_signed_in = false;
        self.content = None;
        let expected = self.expected.ok_or(SetupError::Missing)?;
        let mut needs_overwriting = false;
        for (turn, number) in self.reached.clone().into_iter().enumerate() {
            if turn == 0 && !self.folders.is_empty() {
                self.find_user_folder(number, password, control)?;
            }
            let place = self.only(number);
            let mut target = access(&place, password)?;
            self.check_file(&mut *target, expected, control)?;
            drop(target);
            needs_overwriting |= self.examine(number, &place, expected, password, control)?;
        }
        self.has_signed_in = !self.reached.is_empty();
        let is_new = needs_overwriting && !self.overwrites_directly;
        Ok(is_new.then_some(Concern::OverwritesDirectly))
    }

    /// The place with only one of its addresses.
    fn only(&self, number: usize) -> ServerPlace {
        ServerPlace {
            addresses: some_of(&self.place.addresses, &[number]),
            ..self.place.clone()
        }
    }

    /// Takes the first path that exists at the server (NET-18). The next one is
    /// tried only after an answer that says that this one is missing.
    fn find_user_folder(
        &mut self,
        number: usize,
        password: &SecretText,
        control: &JobControl,
    ) -> Result<()> {
        for folders in self.folders.clone() {
            let Some(folder) = folders.get(number) else {
                break;
            };
            let exists = |setup: &Self, address: &webdav::Address| {
                let mut place = setup.only(number);
                if let Addresses::WebDav(routes) = &mut place.addresses {
                    for route in routes {
                        route.address = address.clone();
                    }
                }
                match access(&place, password)?.look(Place::Database, control) {
                    Ok(_) => Ok(true),
                    Err(TargetError::NoFolder | TargetError::Missing) => Ok(false),
                    Err(error) => Err(SetupError::from(error)),
                }
            };
            if exists(self, &folder.file)? {
                if let Addresses::WebDav(routes) = &mut self.place.addresses {
                    for (route, folder) in routes.iter_mut().zip(&folders) {
                        route.address = folder.file.clone();
                    }
                }
                return Ok(());
            }
            if exists(self, &folder.probe)? {
                return Err(TargetError::NoFolder.into());
            }
        }
        Err(SetupError::NoUserFolder)
    }

    /// Whether the file is there as the user expects it.
    fn check_file(
        &mut self,
        target: &mut dyn Target,
        expected: Expected,
        control: &dyn Control,
    ) -> Result<()> {
        let is_there = target.look(Place::Database, control)?.is_some();
        match (expected, is_there) {
            (Expected::Nothing, false) => return Ok(()),
            (Expected::Nothing, true) => return Err(SetupError::Exists),
            (Expected::Database, false) => return Err(SetupError::Missing),
            (Expected::Database, true) => {}
        }
        let limits = Limits::DESKTOP;
        let content = target.load(Place::Database, limits.file_size, control);
        let content = content.map_err(|error| match error {
            TargetError::Missing => SetupError::Missing,
            error => error.into(),
        })?;
        LockedFile::read(&content, &limits).map_err(|error| SetupError::Database(error.into()))?;
        self.content = Some(content);
        Ok(())
    }

    /// Tries out what the server can do, and keeps it with the address. Returns
    /// whether the file can only be overwritten.
    fn examine(
        &mut self,
        number: usize,
        place: &ServerPlace,
        expected: Expected,
        password: &SecretText,
        control: &JobControl,
    ) -> Result<bool> {
        let keeps_more = self.place.kind.keeps_more_than_the_file();
        let Addresses::WebDav(routes) = &mut self.place.addresses else {
            // The first sync finds out whether a share can do it.
            return Ok(false);
        };
        let mut target = place.web_dav(password.expose()).map_err(no_access)?;
        let findings = match target.examine(control) {
            Ok(findings) => findings,
            // This user may only read. Changes of others still come in.
            Err(TargetError::NotAllowed) if expected == Expected::Database => {
                return Ok(false);
            }
            Err(error) => return Err(error.into()),
        };
        let writes_in_place = findings.keeps_whole || keeps_more;
        if let Some(route) = routes.get_mut(number) {
            route.checks_versions = findings.checks_versions;
            route.writes_in_place = writes_in_place;
        }
        Ok(!findings.renames && !(findings.checks_versions && writes_in_place))
    }

    /// The database that was found, for a new working copy.
    pub(crate) fn content(&self) -> Option<&[u8]> {
        self.content.as_deref()
    }

    /// The name of the file at the server.
    #[must_use]
    pub fn file_name(&self) -> String {
        self.place.file_name()
    }

    /// The place for
    /// [`Config::add_checked_target`](crate::config::Config::add_checked_target), or
    /// `None` if [`ServerSetup::sign_in`] has not succeeded yet.
    #[must_use]
    pub fn finish(&self) -> Option<CheckedPlace> {
        let expected = self.expected.filter(|_| self.has_signed_in);
        expected.map(|expected| CheckedPlace {
            place: TargetPlace::Server(self.place.clone()),
            expected,
            mount_point: None,
            overwrites_directly: self.overwrites_directly,
        })
    }
}

/// The addresses with these numbers.
fn some_of(addresses: &Addresses, numbers: &[usize]) -> Addresses {
    fn pick<T: Clone>(all: &[T], numbers: &[usize]) -> Vec<T> {
        let picked = numbers.iter().filter_map(|number| all.get(*number));
        picked.cloned().collect()
    }
    match addresses {
        Addresses::WebDav(routes) => Addresses::WebDav(pick(routes, numbers)),
        Addresses::Smb(addresses) => Addresses::Smb(pick(addresses, numbers)),
    }
}

fn patience(is_first: bool) -> Patience {
    let usual = Patience::default();
    if is_first {
        return usual;
    }
    Patience {
        connect: FOR_ANOTHER,
        ..usual
    }
}

fn no_access(reason: NoAccess) -> SetupError {
    SetupError::Server(match reason {
        NoAccess::NotAgreed => TargetError::Unprotected,
        NoAccess::Wrong(error) => error,
    })
}

fn access(place: &ServerPlace, password: &SecretText) -> Result<Box<dyn Target + Send>> {
    place.access(password.expose(), false).map_err(no_access)
}

/// A certificate that the server of a target shows now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenCertificate {
    /// The number of the address, for [`ServerPlace::trust`].
    pub address: usize,
    /// The one that the user has confirmed for this address, if there is one.
    pub before: Option<CertificateFingerprint>,
    /// The one that is there.
    pub certificate: Certificate,
    /// Whether a sync accepts it.
    pub is_accepted: bool,
}

/// Looks at the certificates of the server of a target (NET-14). No login is sent.
/// Returns the first one that a sync does not accept, or the first one of all.
///
/// Needs a thread of its own.
///
/// # Errors
///
/// [`TargetError::Refused`] if the target has no address with a certificate, and
/// the errors of the connection.
pub fn look_at_certificate(
    place: &ServerPlace,
    control: &JobControl,
) -> core::result::Result<SeenCertificate, TargetError> {
    let Addresses::WebDav(routes) = &place.addresses else {
        return Err(TargetError::Refused);
    };
    let mut first = None;
    let mut problem = TargetError::Refused;
    let encrypted = routes.iter().enumerate();
    let encrypted = encrypted.filter(|(_, route)| route.address.is_encrypted());
    for (address, route) in encrypted {
        let seen = webdav::certificate_of(&route.address, patience(first.is_none()), control);
        let certificate = match seen {
            Ok(certificate) => certificate,
            Err(error @ TargetError::Cancelled) => return Err(error),
            Err(error) => {
                problem = error;
                continue;
            }
        };
        let (before, is_accepted) = match route.trust {
            Trust::Authorities => (None, certificate.is_trusted),
            Trust::Exactly(before) => (Some(before), before == certificate.fingerprint),
        };
        let seen = SeenCertificate {
            address,
            before,
            certificate,
            is_accepted,
        };
        if !is_accepted {
            return Ok(seen);
        }
        first.get_or_insert(seen);
    }
    first.ok_or(problem)
}
