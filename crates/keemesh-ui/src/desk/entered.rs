//! What the user has entered to unlock a database, and what it can mean.

use std::path::PathBuf;

use keemesh_core::{self as core, secret::SecretText};
use keemesh_service::{Credentials, Error, Result, read_key_file};

/// A password and a key file as they are on the page.
pub(super) struct Entered {
    pub(super) password: SecretText,
    pub(super) key_file: Option<PathBuf>,
}

/// The credentials that can be meant, the likely ones first.
pub(super) struct Meanings {
    pub(super) credentials: Vec<Credentials>,
    /// Neither a password nor a key file was entered.
    is_nothing: bool,
}

impl Entered {
    /// Reads the key file.
    ///
    /// "No password" can be meant in two ways: a database can have an empty
    /// password or none at all, and both look the same to whoever types
    /// nothing.
    pub(super) fn meanings(self) -> Result<Meanings> {
        let is_empty = self.password.is_empty();
        let mut passwords = vec![Some(self.password)];
        if is_empty && self.key_file.is_some() {
            passwords.insert(0, None);
        }
        let is_nothing = is_empty && self.key_file.is_none();
        let credentials = passwords.into_iter().map(|password| {
            let key_file = self.key_file.as_deref().map(read_key_file).transpose()?;
            Ok(Credentials { password, key_file })
        });
        Ok(Meanings {
            credentials: credentials.collect::<Result<_>>()?,
            is_nothing,
        })
    }
}

impl Meanings {
    /// Tries one after the other until one is not the wrong key.
    pub(super) fn try_each<T>(
        self,
        mut attempt: impl FnMut(Credentials) -> Result<T>,
    ) -> Result<T> {
        let is_nothing = self.is_nothing;
        let attempts = self.credentials.into_iter().map(&mut attempt);
        first_that_fits(attempts, is_nothing)
    }

    /// Makes something of each of them that is tried later.
    pub(super) fn map<T>(self, make: impl FnMut(Credentials) -> Option<T>) -> Attempts<T> {
        Attempts {
            jobs: self.credentials.into_iter().filter_map(make).collect(),
            is_nothing: self.is_nothing,
        }
    }
}

/// Jobs of which each tries one meaning.
pub(super) struct Attempts<T> {
    jobs: Vec<T>,
    is_nothing: bool,
}

impl<J> Attempts<J> {
    pub(super) fn run<T>(self, run: impl FnMut(J) -> Result<T>) -> Result<T> {
        first_that_fits(self.jobs.into_iter().map(run), self.is_nothing)
    }
}

fn first_that_fits<T>(attempts: impl Iterator<Item = Result<T>>, is_nothing: bool) -> Result<T> {
    let wrong = |result: &Result<T>| matches!(result, Err(Error::Core(core::Error::WrongKey)));
    let mut result = Err(Error::Core(core::Error::NoKey));
    for attempt in attempts {
        result = attempt;
        if !wrong(&result) {
            return result;
        }
    }
    if is_nothing {
        // Nothing was entered, and that was not the key.
        return Err(Error::Core(core::Error::NoKey));
    }
    result
}
