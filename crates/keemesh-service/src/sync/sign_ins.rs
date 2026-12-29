//! The passwords for the servers of the sync targets (CFG-02, NET-24).

use core::fmt;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc},
    thread,
    time::Duration,
};

use keemesh_core::{
    model::Uuid,
    secret::{SecretText, SharedText},
};
use keemesh_platform::{Asking, SecretStore, SecretStoreError};
use keemesh_sync::target::Control;

use super::TargetId;

/// How often a waiting sync looks whether it was cancelled.
const LOOK: Duration = Duration::from_millis(50);

/// Gives the passwords of the servers to a sync.
///
/// They come from the store of the system. What it does not have, or is not to
/// have, is asked once and stays in memory until the program ends. Nothing of
/// that is ever written into the configuration.
pub struct SignIns {
    store: Arc<dyn SecretStore>,
    known: Mutex<Known>,
}

#[derive(Default)]
struct Known {
    entered: BTreeMap<TargetId, SharedText>,
    /// The targets for which the user has not opened the store. The system does not
    /// ask again on its own.
    dismissed: BTreeSet<TargetId>,
}

/// Why there is no password.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NoPassword {
    Unknown,
    Cancelled,
}

impl fmt::Debug for SignIns {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignIns").finish_non_exhaustive()
    }
}

impl SignIns {
    /// `store` is the one of the system.
    #[must_use]
    pub fn new(store: Arc<dyn SecretStore>) -> Self {
        Self {
            store,
            known: Mutex::default(),
        }
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The user has entered the password for a target.
    pub fn enter(&self, target: TargetId, password: SecretText) {
        let mut known = self.known();
        known.dismissed.remove(&target);
        known.entered.insert(target, password.into());
    }

    /// Gives the password that was entered for a target to the store of the
    /// system, under this identifier. After that it comes from there, and is no
    /// longer in memory.
    ///
    /// Waits for the system and perhaps for the user, so it needs a thread of its
    /// own.
    ///
    /// # Errors
    ///
    /// Those of [`SecretStore::store`]. The password stays in memory, and is asked
    /// again after the next start of the program.
    pub fn keep(&self, target: TargetId, secret: Uuid) -> Result<(), SecretStoreError> {
        let password = self.known().entered.get(&target).cloned();
        // The user has removed the target in the meantime.
        let Some(password) = password else {
            return Ok(());
        };
        let copy = SecretText::from(password.expose().to_owned());
        self.store.store(secret, &copy)?;
        let mut known = self.known();
        match known.entered.get(&target) {
            // Another one was entered since then. It has its own way to the store.
            Some(present) if *present != password => {}
            Some(_) => {
                known.entered.remove(&target);
            }
            None => {
                // The target is gone, and nobody would ever delete this entry.
                drop(known);
                self.store.delete(secret)?;
            }
        }
        Ok(())
    }

    /// Forgets what is in memory about a target that is no longer used.
    pub fn forget(&self, target: TargetId) {
        let mut known = self.known();
        known.entered.remove(&target);
        known.dismissed.remove(&target);
    }

    /// Deletes an entry of the store of the system. Needs a thread of its own.
    ///
    /// # Errors
    ///
    /// Those of [`SecretStore::delete`]. The entry may still be there.
    pub fn delete(&self, secret: Uuid) -> Result<(), SecretStoreError> {
        self.store.delete(secret)
    }

    /// The password for a target. `is_by_hand` says that the user waits for this
    /// sync and has asked for it.
    ///
    /// The system can show a dialog for this and wait for the user. A cancellation
    /// ends the waiting, the dialog stays.
    pub(crate) fn password_of(
        &self,
        target: TargetId,
        secret: Option<Uuid>,
        asking: Asking,
        is_by_hand: bool,
        control: &dyn Control,
    ) -> Result<SharedText, NoPassword> {
        {
            let known = self.known();
            if let Some(password) = known.entered.get(&target) {
                return Ok(password.clone());
            }
            if known.dismissed.contains(&target) && !is_by_hand {
                return Err(NoPassword::Unknown);
            }
        }
        let secret = secret.ok_or(NoPassword::Unknown)?;
        let (sender, receiver) = mpsc::channel();
        let store = Arc::clone(&self.store);
        let fetch = move || {
            // Nobody waits any more after a cancellation.
            let _ = sender.send(store.fetch(secret, asking));
        };
        let started = thread::Builder::new()
            .name("secret".to_owned())
            .spawn(fetch);
        started.map_err(|_| NoPassword::Unknown)?;
        let result = loop {
            if control.is_cancelled() {
                return Err(NoPassword::Cancelled);
            }
            match receiver.recv_timeout(LOOK) {
                Ok(result) => break result,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(NoPassword::Unknown),
            }
        };
        let mut known = self.known();
        match result {
            Ok(Some(password)) => {
                known.dismissed.remove(&target);
                Ok(password.into())
            }
            Err(SecretStoreError::Refused) if asking == Asking::Allowed => {
                known.dismissed.insert(target);
                Err(NoPassword::Unknown)
            }
            Ok(None) | Err(_) => Err(NoPassword::Unknown),
        }
    }
}

#[cfg(test)]
mod tests {
    use keemesh_platform::testing::{MemorySecrets, StoreState};

    use super::*;
    use crate::JobControl;

    const ONE: TargetId = TargetId(Uuid::from_bytes([1; 16]));
    const SECRET: Uuid = Uuid::from_bytes([9; 16]);

    fn secret(text: &str) -> SecretText {
        text.to_owned().into()
    }

    struct Scene {
        store: MemorySecrets,
        sign_ins: SignIns,
    }

    impl Scene {
        fn new() -> Self {
            let store = MemorySecrets::default();
            Self {
                sign_ins: SignIns::new(Arc::new(store.clone())),
                store,
            }
        }

        fn ask(&self, asking: Asking, is_by_hand: bool) -> Result<String, NoPassword> {
            let control = JobControl::default();
            let found = self
                .sign_ins
                .password_of(ONE, Some(SECRET), asking, is_by_hand, &control);
            found.map(|password| password.expose().to_owned())
        }
    }

    #[test]
    fn a_password_goes_from_memory_to_the_store() {
        let scene = Scene::new();
        assert_eq!(scene.ask(Asking::Allowed, false), Err(NoPassword::Unknown));
        scene.sign_ins.enter(ONE, secret("long and random"));
        let expected = Ok("long and random".to_owned());
        assert_eq!(scene.ask(Asking::Never, false), expected);
        scene.sign_ins.keep(ONE, SECRET).unwrap();
        assert_eq!(scene.store.secrets(), ["long and random"]);
        assert!(scene.sign_ins.known().entered.is_empty());
        assert_eq!(scene.ask(Asking::Never, false), expected);
        scene.sign_ins.delete(SECRET).unwrap();
        assert!(scene.store.secrets().is_empty());
        assert_eq!(scene.ask(Asking::Allowed, true), Err(NoPassword::Unknown));
    }

    #[test]
    fn without_a_store_it_stays_in_memory() {
        let scene = Scene::new();
        for (state, error) in [
            (StoreState::Missing, SecretStoreError::Unavailable),
            (StoreState::Dismissed, SecretStoreError::Refused),
        ] {
            scene.store.set(state);
            scene.sign_ins.enter(ONE, secret("x"));
            assert_eq!(scene.sign_ins.keep(ONE, SECRET), Err(error));
            assert_eq!(scene.ask(Asking::Allowed, false), Ok("x".to_owned()));
            scene.sign_ins.forget(ONE);
            assert_eq!(scene.ask(Asking::Never, true), Err(NoPassword::Unknown));
        }
        assert!(scene.store.secrets().is_empty());
    }

    /// Whoever has closed the dialog of the system does not want to see it with
    /// every sync.
    #[test]
    fn the_system_asks_once() {
        let scene = Scene::new();
        scene.store.store(SECRET, &secret("kept")).unwrap();
        // Nobody is there: no dialog, and the next time it is asked for.
        scene.store.set(StoreState::Dismissed);
        assert_eq!(scene.ask(Asking::Never, false), Err(NoPassword::Unknown));
        assert_eq!(scene.store.questions(), 0);
        for _ in 0..3 {
            assert_eq!(scene.ask(Asking::Allowed, false), Err(NoPassword::Unknown));
            assert_eq!(scene.store.questions(), 1);
        }
        // The user wants it.
        assert_eq!(scene.ask(Asking::Allowed, true), Err(NoPassword::Unknown));
        assert_eq!(scene.store.questions(), 2);
        scene.store.set(StoreState::Locked);
        assert_eq!(scene.ask(Asking::Allowed, true), Ok("kept".to_owned()));
        assert_eq!(scene.ask(Asking::Allowed, false), Ok("kept".to_owned()));
    }

    /// A target that is removed while its password is on the way to the store
    /// leaves nothing there.
    #[test]
    fn nothing_stays_of_a_target_that_is_gone() {
        struct Slow(MemorySecrets, Mutex<Option<Arc<SignIns>>>);
        impl SecretStore for Slow {
            fn store(&self, id: Uuid, secret: &SecretText) -> Result<(), SecretStoreError> {
                self.0.store(id, secret)?;
                if let Some(sign_ins) = self.1.lock().unwrap().take() {
                    sign_ins.forget(ONE);
                }
                Ok(())
            }

            fn fetch(&self, _: Uuid, _: Asking) -> Result<Option<SecretText>, SecretStoreError> {
                Ok(None)
            }

            fn delete(&self, id: Uuid) -> Result<(), SecretStoreError> {
                self.0.delete(id)
            }
        }
        let store = MemorySecrets::default();
        let slow = Arc::new(Slow(store.clone(), Mutex::new(None)));
        let sign_ins = Arc::new(SignIns::new(Arc::<Slow>::clone(&slow)));
        *slow.1.lock().unwrap() = Some(Arc::clone(&sign_ins));
        sign_ins.enter(ONE, secret("x"));
        sign_ins.keep(ONE, SECRET).unwrap();
        assert!(store.secrets().is_empty());
        // Gone before it begins.
        sign_ins.keep(ONE, SECRET).unwrap();
        assert!(store.secrets().is_empty());
    }

    /// A dialog of the system can be open for hours.
    #[test]
    fn a_cancelled_sync_does_not_wait_for_the_user() {
        struct Never(Mutex<mpsc::Receiver<()>>);
        impl SecretStore for Never {
            fn store(&self, _: Uuid, _: &SecretText) -> Result<(), SecretStoreError> {
                Ok(())
            }

            fn fetch(&self, _: Uuid, _: Asking) -> Result<Option<SecretText>, SecretStoreError> {
                let _ = self.0.lock().unwrap().recv();
                Ok(None)
            }

            fn delete(&self, _: Uuid) -> Result<(), SecretStoreError> {
                Ok(())
            }
        }
        let (end, wait) = mpsc::channel();
        let sign_ins = SignIns::new(Arc::new(Never(Mutex::new(wait))));
        let control = JobControl::default();
        let result = thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(20));
                control.cancel();
            });
            sign_ins.password_of(ONE, Some(SECRET), Asking::Allowed, false, &control)
        });
        assert_eq!(result.unwrap_err(), NoPassword::Cancelled);
        drop(end);
    }

    #[test]
    fn debug_output_shows_nothing() {
        let scene = Scene::new();
        scene.sign_ins.enter(ONE, secret("hidden"));
        assert_eq!(format!("{:?}", scene.sign_ins), "SignIns { .. }");
    }
}
