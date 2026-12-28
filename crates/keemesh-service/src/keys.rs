//! The keys of an open database (KDBX-13, KDBX-13a).

use std::{
    collections::VecDeque,
    fmt,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use keemesh_core::{
    Result,
    crypto::Control,
    file,
    kdbx::{Confirmed, FormatVersion, Limits, LockedFile, TransformedKey},
    key::CompositeKey,
};

use crate::derivation::run_alone;

/// How many derived keys are kept. A database with several targets, each of them
/// written last by another program, has one for each of these files.
const MOST: usize = 4;

/// Opens every file that has the master key of the session.
///
/// The composite key, a hash of what the user has entered, stays in memory until
/// the database is locked. Another program gives the file a new salt with every
/// save, and the key for it can only be derived from this one.
pub(crate) struct KeyRing {
    composite: Arc<CompositeKey>,
    /// The one that was used last is the first one.
    derived: Mutex<VecDeque<Arc<TransformedKey>>>,
}

/// An opened file.
#[derive(Debug)]
pub(crate) struct OpenedFile {
    pub(crate) content: file::Opened,
    pub(crate) key: Arc<TransformedKey>,
    /// The master key from which it was derived.
    pub(crate) master_key: Arc<CompositeKey>,
    /// The version of the format of this file. A save can choose another one.
    pub(crate) version: FormatVersion,
}

impl fmt::Debug for KeyRing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeyRing").finish_non_exhaustive()
    }
}

impl KeyRing {
    /// The keys from what the user has entered.
    pub(crate) fn new(composite: CompositeKey) -> Self {
        Self {
            composite: Arc::new(composite),
            derived: Mutex::default(),
        }
    }

    /// The master key, from which all others are derived.
    pub(crate) fn master_key(&self) -> &Arc<CompositeKey> {
        &self.composite
    }

    /// Derives a key as soon as no other derivation is running, and remembers it.
    pub(crate) fn derive(
        &self,
        control: &dyn Control,
        derive: impl FnOnce(&CompositeKey) -> Result<TransformedKey>,
    ) -> Result<Arc<TransformedKey>> {
        let key = Arc::new(run_alone(control, || derive(&self.composite))?);
        self.remember(&key);
        Ok(key)
    }

    /// Opens a file. The expensive derivation runs only if no key is at hand for
    /// its salt and its parameters.
    ///
    /// # Errors
    ///
    /// Those of the core, above all [`keemesh_core::Error::WrongKey`] and
    /// [`keemesh_core::Error::ConfirmationNeeded`].
    pub(crate) fn open(
        &self,
        data: &[u8],
        confirmed: &Confirmed,
        control: &dyn Control,
    ) -> Result<OpenedFile> {
        let file = LockedFile::read(data, &Limits::DESKTOP)?;
        let kdf = file.header().kdf();
        let known = self.lock().iter().find(|key| key.fits(kdf)).cloned();
        let key = match known {
            Some(key) => key,
            None => {
                let derive = || file.derive_key(&self.composite, confirmed, control);
                Arc::new(run_alone(control, derive)?)
            }
        };
        let content = file::open_with(&file, &key, &Limits::DESKTOP, control)?;
        // Only a key that has opened something is worth a place.
        self.remember(&key);
        Ok(OpenedFile {
            content,
            key,
            master_key: Arc::clone(&self.composite),
            version: file.header().version(),
        })
    }

    fn remember(&self, key: &Arc<TransformedKey>) {
        let mut derived = self.lock();
        derived.retain(|other| !other.fits(key.kdf()));
        derived.push_front(Arc::clone(key));
        derived.truncate(MOST);
    }

    fn lock(&self) -> MutexGuard<'_, VecDeque<Arc<TransformedKey>>> {
        self.derived.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use keemesh_core::{
        Error,
        crypto::{NoControl, Progress},
        edit,
        kdbx::Settings,
        model::Time,
    };

    use super::*;
    use crate::testing::{PASSWORD, credentials, quick_kdf};

    fn ring(password: &str) -> KeyRing {
        KeyRing::new(credentials(password).into_key(false).unwrap())
    }

    /// An empty database with a salt of its own.
    fn file(password: &str) -> Vec<u8> {
        let mut settings = Settings::for_new_database().unwrap();
        settings.kdf = quick_kdf();
        let key = credentials(password).into_key(true).unwrap();
        let key = settings.renew_key(&key, &NoControl).unwrap();
        let database = edit::new_database("Example", "Example", Time::now()).unwrap();
        file::save(&database, &settings, &key, &Limits::DESKTOP).unwrap()
    }

    /// Counts the derivations.
    #[derive(Default)]
    struct Counter(std::cell::Cell<u32>);

    impl Control for Counter {
        fn is_cancelled(&self) -> bool {
            false
        }

        fn progress(&self, _: Progress) {
            self.0.set(self.0.get() + 1);
        }
    }

    fn open(ring: &KeyRing, file: &[u8]) -> (Result<OpenedFile>, bool) {
        let counter = Counter::default();
        let result = ring.open(file, &Confirmed::nothing(), &counter);
        (result, counter.0.get() > 0)
    }

    #[test]
    fn a_key_is_derived_once_for_a_salt() {
        let ring = ring(PASSWORD);
        let files: Vec<_> = (0..=MOST).map(|_| file(PASSWORD)).collect();
        for file in &files[..MOST] {
            let (first, has_derived) = open(&ring, file);
            assert!(first.is_ok() && has_derived);
        }
        for file in &files[..MOST] {
            let (again, has_derived) = open(&ring, file);
            assert!(again.is_ok() && !has_derived);
        }
        // One more takes the place of the one that was used longest ago.
        assert!(open(&ring, &files[MOST]).1);
        assert!(!open(&ring, &files[1]).1);
        assert!(open(&ring, &files[0]).1);
    }

    #[test]
    fn a_file_with_another_master_key_stays_closed() {
        let ring = ring(PASSWORD);
        let own = file(PASSWORD);
        assert!(open(&ring, &own).0.is_ok());
        for _ in 0..MOST {
            let (result, _) = open(&ring, &file("another one"));
            assert_eq!(result.unwrap_err(), Error::WrongKey);
        }
        // They have not taken the place of the right one.
        assert!(!open(&ring, &own).1);
    }
}
