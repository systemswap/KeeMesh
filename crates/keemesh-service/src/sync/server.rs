//! A central file on a server (NET-01 to NET-24).

use core::fmt;

use keemesh_core::{model::Uuid, secret::SecretText};
use keemesh_sync::{
    browse::Browse,
    smb::{self, Smb},
    target::{Target, TargetError},
    tls::{CertificateFingerprint, Trust},
    webdav::{self, WebDav},
};

/// What kind of server the user has chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerKind {
    /// Any WebDAV server.
    WebDav,
    /// A share of Windows or of a storage in the network.
    Smb,
    /// Nextcloud, a WebDAV server whose paths are known (NET-18).
    Nextcloud,
    /// ownCloud, the same.
    OwnCloud,
}

impl ServerKind {
    /// Every kind.
    pub const ALL: [Self; 4] = [Self::WebDav, Self::Smb, Self::Nextcloud, Self::OwnCloud];

    /// A stable name for the configuration and the user interface.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::WebDav => "webdav",
            Self::Smb => "smb",
            Self::Nextcloud => "nextcloud",
            Self::OwnCloud => "owncloud",
        }
    }

    /// Whether the server keeps more about a file than the file itself: for whom it
    /// is shared, and its earlier versions. All of that is lost when another file
    /// takes its place, so the database is written in its place there, also if the
    /// server keeps the half of a file when the connection breaks. The next sync puts
    /// that right (SYNC-26, SYNC-29a).
    #[must_use]
    pub const fn keeps_more_than_the_file(self) -> bool {
        match self {
            Self::Nextcloud | Self::OwnCloud => true,
            Self::WebDav | Self::Smb => false,
        }
    }
}

/// The addresses of a file on a server, the preferred one first (NET-03).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Addresses {
    /// Over WebDAV, each with the certificate that the server has to have and
    /// with what was found out about the way.
    WebDav(Vec<webdav::Route>),
    /// In a share.
    Smb(Vec<smb::Address>),
}

/// A central file on a server, with everything that the user has agreed to.
///
/// The password is not part of it (CFG-02). `Debug` shows neither the user nor an
/// address (SEC-43).
#[derive(Clone, PartialEq, Eq)]
pub struct ServerPlace {
    /// What the user has chosen. It says how the target is called, nothing more.
    pub kind: ServerKind,
    /// The ways to the file.
    pub addresses: Addresses,
    /// The name with which the program signs in.
    pub user: String,
    /// Which entry of the store of the system has the password. `None` if it was
    /// not to be kept or could not be.
    pub secret: Option<Uuid>,
    /// The user has agreed that the connection is not encrypted (NET-11).
    pub allows_unencrypted: bool,
    /// The user has agreed that everybody on the way can read the password. This
    /// is only so if the server wanted that at the setup already (NET-11).
    pub allows_readable_password: bool,
    /// The user has agreed to a version of SMB before 3.0 (NET-20).
    pub allows_old_versions: bool,
}

/// Why a server cannot be asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NoAccess {
    /// The user has not agreed to a connection without encryption.
    NotAgreed,
    /// The addresses or the name make no sense together.
    Wrong(TargetError),
}

const WRONG: NoAccess = NoAccess::Wrong(TargetError::Refused);

impl ServerPlace {
    /// The address that is shown to the user of this device.
    #[must_use]
    pub fn shown(&self) -> String {
        self.shown_at(0).unwrap_or_default()
    }

    /// The same for the address with this number.
    #[must_use]
    pub fn shown_at(&self, address: usize) -> Option<String> {
        match &self.addresses {
            Addresses::WebDav(routes) => routes.get(address).map(|route| route.address.shown()),
            Addresses::Smb(addresses) => addresses.get(address).map(smb::Address::shown),
        }
    }

    /// The name of the file.
    #[must_use]
    pub fn file_name(&self) -> String {
        let name = match &self.addresses {
            Addresses::WebDav(routes) => routes.first().map(|route| route.address.file_name()),
            Addresses::Smb(all) => all.first().map(|address| address.file_name().to_owned()),
        };
        name.unwrap_or_default()
    }

    /// Whether somebody on the way can read what is sent (NET-11). Over SMB this
    /// depends on the server, and the password never goes out.
    #[must_use]
    pub fn is_unencrypted(&self) -> bool {
        match &self.addresses {
            Addresses::WebDav(routes) => routes.iter().any(|route| !route.address.is_encrypted()),
            Addresses::Smb(_) => false,
        }
    }

    /// Whether the server proves with a certificate who it is.
    #[must_use]
    pub fn has_certificate(&self) -> bool {
        match &self.addresses {
            Addresses::WebDav(routes) => routes.iter().any(|route| route.address.is_encrypted()),
            Addresses::Smb(_) => false,
        }
    }

    /// Whether both have an address in common, and so are the same file.
    #[must_use]
    pub fn is_same_file(&self, other: &Self) -> bool {
        match (&self.addresses, &other.addresses) {
            (Addresses::WebDav(own), Addresses::WebDav(others)) => own.iter().any(|route| {
                let mut others = others.iter();
                others.any(|other| other.address == route.address)
            }),
            (Addresses::Smb(own), Addresses::Smb(others)) => {
                own.iter().any(|address| others.contains(address))
            }
            _ => false,
        }
    }

    /// Accepts exactly this certificate at the address with this number from now on
    /// (NET-13).
    pub fn trust(&mut self, address: usize, certificate: CertificateFingerprint) {
        if let Addresses::WebDav(routes) = &mut self.addresses
            && let Some(route) = routes.get_mut(address)
        {
            route.trust = Trust::Exactly(certificate);
        }
    }

    /// The login for a WebDAV server, if the user has agreed to the connection.
    fn web_login(&self, password: &str) -> Result<webdav::Login, NoAccess> {
        if self.is_unencrypted() && !self.allows_unencrypted {
            return Err(NoAccess::NotAgreed);
        }
        let password = SecretText::from(password.to_owned());
        webdav::Login::new(self.user.clone(), password).ok_or(WRONG)
    }

    fn smb_login(&self, password: &str) -> Result<smb::Login, NoAccess> {
        let password = SecretText::from(password.to_owned());
        smb::Login::new(&self.user, password).ok_or(WRONG)
    }

    /// The folders of the server, beginning in the one of the file, or for SMB with
    /// the shares. Nothing is sent yet.
    pub(crate) fn browse(&self, password: &str) -> Result<Box<dyn Browse>, NoAccess> {
        Ok(match &self.addresses {
            Addresses::WebDav(routes) => {
                let login = self.web_login(password)?;
                let server = webdav::Browser::new(routes.clone(), Some(login));
                let server = server.map_err(|_| WRONG)?;
                Box::new(if self.allows_readable_password {
                    server.with_readable_password()
                } else {
                    server
                })
            }
            Addresses::Smb(addresses) => {
                let login = self.smb_login(password)?;
                let server = smb::Browser::new(addresses.clone(), login).map_err(|_| WRONG)?;
                Box::new(if self.allows_old_versions {
                    server.with_old_versions()
                } else {
                    server
                })
            }
        })
    }

    /// The target at a WebDAV server. Nothing is sent yet.
    pub(crate) fn web_dav(&self, password: &str) -> Result<WebDav, NoAccess> {
        let Addresses::WebDav(routes) = &self.addresses else {
            return Err(WRONG);
        };
        let login = self.web_login(password)?;
        let target = WebDav::new(routes.clone(), Some(login)).map_err(|_| WRONG)?;
        Ok(if self.allows_readable_password {
            target.with_readable_password()
        } else {
            target
        })
    }

    /// The target for one sync. Nothing is sent yet.
    pub(crate) fn access(
        &self,
        password: &str,
        overwrites_directly: bool,
    ) -> Result<Box<dyn Target + Send>, NoAccess> {
        Ok(match &self.addresses {
            Addresses::WebDav(_) => Box::new(self.web_dav(password)?),
            Addresses::Smb(addresses) => {
                let login = self.smb_login(password)?;
                let mut target = Smb::new(addresses.clone(), login).map_err(|_| WRONG)?;
                if self.allows_old_versions {
                    target = target.with_old_versions();
                }
                if overwrites_directly {
                    target = target.with_direct_overwriting();
                }
                Box::new(target)
            }
        })
    }
}

impl fmt::Debug for ServerPlace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerPlace")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}
