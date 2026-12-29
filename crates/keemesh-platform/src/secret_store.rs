//! The place where the system keeps secrets, such as the keyring of a desktop
//! (CFG-02).

use core::fmt;

use keemesh_core::{model::Uuid, secret::SecretText};

/// Whether the system may ask the user for something, for example the password of
/// a locked keyring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asking {
    /// The user is there and waits for this.
    Allowed,
    /// The user is doing something else or is not there.
    Never,
}

/// Why the system does not keep or give a secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SecretStoreError {
    /// There is no such place, or it cannot be used.
    Unavailable,
    /// It is locked, and the user has not opened it or must not be asked.
    Refused,
}

impl SecretStoreError {
    /// A fixed name for the user interface, which has the text for it (ARC-06).
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::Unavailable => "secret-store-unavailable",
            Self::Refused => "secret-store-refused",
        }
    }
}

impl fmt::Display for SecretStoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for SecretStoreError {}

/// Keeps secrets of this program in the system.
///
/// Every call waits for the system, and with [`Asking::Allowed`] also for the
/// user, so it needs a thread of its own. A secret is named by a random
/// identifier. Nothing in the store says what it is for.
pub trait SecretStore: Send + Sync {
    /// Keeps a secret. It replaces the one with the same identifier. The user can
    /// be asked to open the store.
    ///
    /// # Errors
    ///
    /// Every [`SecretStoreError`]. Nothing was kept then.
    fn store(&self, id: Uuid, secret: &SecretText) -> Result<(), SecretStoreError>;

    /// The secret with this identifier, or `None` if the store has none.
    ///
    /// # Errors
    ///
    /// Every [`SecretStoreError`].
    fn fetch(&self, id: Uuid, asking: Asking) -> Result<Option<SecretText>, SecretStoreError>;

    /// Deletes the secret with this identifier, if there is one. The user can be
    /// asked to open the store.
    ///
    /// # Errors
    ///
    /// Every [`SecretStoreError`]. The secret may still be there.
    fn delete(&self, id: Uuid) -> Result<(), SecretStoreError>;
}

/// The store of the system. Where there is none, every call says so.
#[must_use]
pub fn system_secret_store() -> Box<dyn SecretStore> {
    #[cfg(target_os = "linux")]
    return Box::new(crate::linux::Keyring::default());
    #[cfg(windows)]
    return Box::new(crate::windows::CredentialManager);
    #[cfg(not(any(target_os = "linux", windows)))]
    Box::new(NoSecretStore)
}

/// Stands in on a platform without an implementation.
#[cfg(not(any(target_os = "linux", windows)))]
struct NoSecretStore;

#[cfg(not(any(target_os = "linux", windows)))]
impl SecretStore for NoSecretStore {
    fn store(&self, _: Uuid, _: &SecretText) -> Result<(), SecretStoreError> {
        Err(SecretStoreError::Unavailable)
    }

    fn fetch(&self, _: Uuid, _: Asking) -> Result<Option<SecretText>, SecretStoreError> {
        Err(SecretStoreError::Unavailable)
    }

    fn delete(&self, _: Uuid) -> Result<(), SecretStoreError> {
        Err(SecretStoreError::Unavailable)
    }
}
