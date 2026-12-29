//! The shares of a server and the folders in them (9.4).

use core::fmt;

use super::{address::Address, files::Files, login::Login, names, server::Server};
use crate::{
    browse::Browse,
    setup::{Patience, SetupProblem},
    target::{Control, Listed, Result, TargetError},
};

/// A server that is asked for its shares and for what is in them. The first piece
/// of a path is a share.
///
/// All of it happens in one session. Another share does not need another login.
///
/// `Debug` shows neither the address nor the login (SEC-43).
pub struct Browser {
    server: Server,
}

impl Browser {
    /// `addresses` are the ways to the server, the preferred one first (NET-03).
    /// The shares and files that they name do not count.
    ///
    /// # Errors
    ///
    /// [`SetupProblem::NoAddress`].
    pub fn new(addresses: Vec<Address>, login: Login) -> core::result::Result<Self, SetupProblem> {
        if addresses.is_empty() {
            return Err(SetupProblem::NoAddress);
        }
        Ok(Self {
            server: Server::new(addresses, login).without_share(),
        })
    }

    /// The same, but it waits for another time.
    #[must_use]
    pub fn with_patience(mut self, patience: Patience) -> Self {
        self.server.patience = patience;
        self
    }

    /// The same, but the connection may use a version of the protocol before 3.0.
    /// The user has to have confirmed that (NET-20).
    #[must_use]
    pub fn with_old_versions(mut self) -> Self {
        self.server.allows_old_versions = true;
        self
    }

    fn shares(&mut self, control: &dyn Control) -> Result<Vec<Listed>> {
        let shares = async |files: &mut Files<'_>| files.session.shares(control).await;
        let shares = self.server.call(control, shares)?;
        // A server that does not want to tell them often says that it has none.
        if shares.is_empty() {
            return Err(TargetError::NotAllowed);
        }
        let shares = shares.into_iter().filter(|name| names::is_name(name));
        Ok(shares
            .map(|name| Listed {
                name,
                is_folder: true,
                size: None,
                modified: None,
            })
            .collect())
    }
}

impl Browse for Browser {
    fn list(&mut self, path: &[String], control: &dyn Control) -> Result<Vec<Listed>> {
        let Some((share, folder)) = path.split_first() else {
            return self.shares(control);
        };
        if !names::is_name(share) {
            return Err(TargetError::Refused);
        }
        let folder = names::path(folder.iter().map(String::as_str)).ok_or(TargetError::Refused)?;
        let listing = self.server.call(control, async |files| {
            files.session.enter(share, control).await?;
            files.list_at(&folder).await
        });
        Ok(listing?.items)
    }
}

impl fmt::Debug for Browser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Browser").finish_non_exhaustive()
    }
}
