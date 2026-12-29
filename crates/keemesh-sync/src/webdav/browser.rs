//! The folders of a server (9.4).

use core::fmt;

use super::{Address, Login, Route, WebDav};
use crate::{
    browse::Browse,
    setup::{Patience, SetupProblem},
    target::{Control, Folder, Listed, Result, Target},
};

/// A server that is asked for what is in its folders.
///
/// `Debug` shows neither the address nor the login (SEC-43).
pub struct Browser {
    /// It is moved from folder to folder.
    target: WebDav,
    /// Where each address begins.
    starts: Vec<Address>,
}

impl Browser {
    /// The folder of the file to which the routes lead is where the server begins.
    /// The file itself need not be there.
    ///
    /// # Errors
    ///
    /// Those of [`WebDav::new`].
    pub fn new(
        routes: Vec<Route>,
        login: Option<Login>,
    ) -> core::result::Result<Self, SetupProblem> {
        let starts = routes.iter().map(|route| route.address.clone()).collect();
        Ok(Self {
            target: WebDav::new(routes, login)?,
            starts,
        })
    }

    /// The same, but the password may go out in a readable form, as in
    /// [`WebDav::with_readable_password`].
    #[must_use]
    pub fn with_readable_password(mut self) -> Self {
        self.target = self.target.with_readable_password();
        self
    }

    /// The same, but it waits for another time.
    #[must_use]
    pub fn with_patience(mut self, patience: Patience) -> Self {
        self.target = self.target.with_patience(patience);
        self
    }
}

impl Browse for Browser {
    fn list(&mut self, path: &[String], control: &dyn Control) -> Result<Vec<Listed>> {
        let starts = &self.starts;
        let file = self.target.name.as_str();
        self.target.server.go(|number| {
            let start = starts.get(number)?;
            start.of_file_below(path, file)
        })?;
        Ok(self.target.list(Folder::OfDatabase, control)?.items)
    }
}

impl fmt::Debug for Browser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Browser").finish_non_exhaustive()
    }
}
