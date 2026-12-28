//! Showing a hidden database again (SEC-03).

use std::sync::Arc;

use keemesh_core::{
    crypto::Control,
    edit, file,
    kdbx::{Limits, LockedFile, Settings, TransformedKey},
    model::Time,
};

use crate::{
    credentials::Credentials,
    derivation::{check, run_alone},
    error::Result,
    storage::{Latest, StoredFile},
};

/// Checks whether somebody may see a hidden database, see
/// [`crate::Session::hide`].
///
/// The file is not needed for that: it can be missing, which is one of the
/// reasons why a database is hidden and not locked.
#[derive(Debug)]
pub struct RevealJob {
    pub(crate) credentials: Credentials,
    pub(crate) settings: Arc<Settings>,
    pub(crate) key: Arc<TransformedKey>,
    pub(crate) pass: Pass,
}

/// The proof that the credentials were the right ones.
#[derive(Debug)]
pub struct Revealed(pub(crate) Pass);

/// For which hiding of which opening of a database a proof is good.
#[derive(Debug, Clone)]
pub(crate) struct Pass {
    pub(crate) file: Arc<Latest<StoredFile>>,
    pub(crate) hiding: u64,
}

impl RevealJob {
    /// Runs the job. It takes as long as unlocking and can be cancelled in the
    /// same way, see [`crate::UnlockJob::run`]: the key is derived with the
    /// salt and the costs of the database.
    ///
    /// # Errors
    ///
    /// The errors of the core, above all [`keemesh_core::Error::WrongKey`].
    /// The database stays hidden and keeps its changes.
    pub fn run(self, control: &dyn Control) -> Result<Revealed> {
        let key = self.credentials.into_key(false)?;
        let lock = lock_of(&self.settings, &self.key)?;
        let kdf = self.key.kdf();
        let key = run_alone(control, || TransformedKey::derive(kdf, &key, control))?;
        LockedFile::read(&lock, &Limits::DESKTOP)?.open_with(&key, control)?;
        check(control)?;
        Ok(Revealed(self.pass))
    }
}

/// An empty database with the key of the hidden one.
///
/// The core hands out no key, so that nobody can compare two of them in a way
/// that takes longer the more of them is right. Opening a file does compare
/// them, in constant time, and is the check that unlocking makes as well.
fn lock_of(settings: &Settings, key: &TransformedKey) -> Result<Vec<u8>> {
    let empty = edit::new_database("", "", Time::now())?;
    Ok(file::save(&empty, settings, key, &Limits::DESKTOP)?)
}
