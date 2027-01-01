//! The choice of the file, when it is known how the server is reached.

use keemesh_core::secret::SecretText;
use keemesh_sync::webdav;

use super::{Result, ServerSetup, UserFolder, no_access, some_of};
use crate::sync::{
    Addresses, EntryField, EntryProblem, Expected, ServerBrowser, ServerEntry, ServerPlace,
    server_entry::name_for_new, server_folders::Start,
};

impl ServerSetup {
    /// The folders of the server, for the user to choose from. Nothing is sent yet.
    ///
    /// Only the addresses that have answered are used.
    ///
    /// # Errors
    ///
    /// [`TargetError::Unprotected`] if the user has not agreed to the connection.
    ///
    /// [`TargetError::Unprotected`]: keemesh_sync::target::TargetError::Unprotected
    pub fn browse(&self, password: &SecretText) -> Result<ServerBrowser> {
        let start = |place: ServerPlace| {
            let reached = ServerPlace {
                addresses: some_of(&place.addresses, &self.reached),
                ..place.clone()
            };
            let server = reached.browse(password.expose()).map_err(no_access)?;
            Ok(Start {
                addresses: place.addresses,
                server,
            })
        };
        let places = if self.folders.is_empty() {
            vec![self.place.clone()]
        } else {
            let place = |folders: &Vec<UserFolder>| {
                let files = folders.iter().map(|folder| folder.probe.clone());
                self.with_files(files)
            };
            self.folders.iter().map(place).collect()
        };
        let starts: Result<_> = places.into_iter().map(start).collect();
        Ok(ServerBrowser::new(starts?, self.folders.is_empty()))
    }

    /// Takes a file in a folder that the browser of this setup has shown. Each name
    /// is one piece of the path, whatever is in it.
    ///
    /// The name of a new file is checked, and it gets the extension of a database if
    /// it has none (DB-11).
    ///
    /// # Errors
    ///
    /// What is wrong with the name.
    pub fn choose(
        &mut self,
        browser: &ServerBrowser,
        folder: &[String],
        name: &str,
        expected: Expected,
    ) -> core::result::Result<(), EntryProblem> {
        let name = match expected {
            Expected::Nothing => name_for_new(name)?,
            Expected::Database => name.to_owned(),
        };
        let addresses = match browser.addresses() {
            Some(Addresses::WebDav(routes)) => {
                let files = routes.iter();
                let files = files.map(|route| route.address.of_file_below(folder, &name));
                let files: Option<Vec<_>> = files.collect();
                files.map(|files| self.with_files(files.into_iter()).addresses)
            }
            Some(Addresses::Smb(addresses)) => {
                let files = addresses.iter();
                let files = files.map(|address| address.of_file_at(folder, &name));
                files.collect::<Option<_>>().map(Addresses::Smb)
            }
            None => None,
        };
        let addresses = addresses.ok_or_else(|| EntryProblem {
            field: EntryField::Path,
            code: "setup-path",
            detail: String::new(),
        })?;
        // If the folder of the user has not been found yet, it still has to be.
        if browser.is_certain() {
            self.folders.clear();
        }
        self.take(addresses, expected);
        Ok(())
    }

    /// Takes the file with a typed path. It is read as in [`ServerEntry::read`].
    ///
    /// # Errors
    ///
    /// What is wrong with the path.
    pub fn choose_typed(
        &mut self,
        path: &str,
        expected: Expected,
    ) -> core::result::Result<(), EntryProblem> {
        let entry = ServerEntry {
            path: path.to_owned(),
            ..self.entry.clone()
        };
        let read = entry.read(self.place.kind, expected)?;
        let addresses = match read.place.addresses {
            Addresses::WebDav(routes) => {
                let files = routes.into_iter().map(|route| route.address);
                self.with_files(files).addresses
            }
            addresses @ Addresses::Smb(_) => addresses,
        };
        self.folders = read.folders;
        self.take(addresses, expected);
        Ok(())
    }

    /// Takes the file that is there instead of the new one that was to be in its
    /// place. This is for the user to say, after [`SetupError::Exists`].
    ///
    /// [`SetupError::Exists`]: crate::sync::SetupError::Exists
    pub fn choose_present(&mut self) {
        let addresses = self.place.addresses.clone();
        self.take(addresses, Expected::Database);
    }

    /// The same server with other files on it. What the user has agreed to and what
    /// is known about the way there stays, but not what was found out about the
    /// folder.
    fn with_files(&self, files: impl Iterator<Item = webdav::Address>) -> ServerPlace {
        let mut place = self.place.clone();
        if let Addresses::WebDav(routes) = &mut place.addresses {
            for (route, file) in routes.iter_mut().zip(files) {
                route.address = file;
                route.checks_versions = false;
                route.writes_in_place = false;
            }
        }
        place
    }

    fn take(&mut self, addresses: Addresses, expected: Expected) {
        self.place.addresses = addresses;
        self.expected = Some(expected);
        self.has_signed_in = false;
        self.overwrites_directly = false;
        self.content = None;
    }
}
