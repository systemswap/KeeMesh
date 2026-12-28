//! What a component of the composite key is.

use crate::{
    crypto::sha256_key,
    error::Result,
    secret::{SecretBytes, SecretKey, SecretText},
    stack::leave_no_trace,
};

/// The kinds of components, in the order in which the format combines them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum ComponentKind {
    /// The master password.
    Password,
    /// A key file.
    KeyFile,
    /// Anything else that can provide a key, for example a hardware key.
    Provider,
}

/// What a component may know about the file for which the key is needed.
#[derive(Debug, Clone, Copy)]
pub struct FileContext<'a> {
    salt: &'a [u8],
}

impl<'a> FileContext<'a> {
    /// The context of a file whose key derivation uses this salt.
    #[must_use]
    pub fn new(salt: &'a [u8]) -> Self {
        Self { salt }
    }

    /// The salt of the key derivation. A hardware key gets it as the
    /// challenge.
    #[must_use]
    pub fn salt(&self) -> &'a [u8] {
        self.salt
    }
}

/// The answer of a component.
#[derive(Debug)]
#[non_exhaustive]
pub enum Contribution {
    /// The part of the key.
    Ready(SecretBytes),
    /// The component has asked the user for something, for example to touch
    /// the hardware key, and has no answer yet.
    Pending,
    /// The component is not at hand.
    Missing,
}

/// A component of the composite key.
///
/// The core knows passwords and key files. Components that need a device are
/// implemented outside of the core, which performs no input and output
/// (ARC-04). An implementation must not show its secret in a debug output or
/// an error.
pub trait KeyComponent: Send + Sync {
    /// The kind of the component. It decides about the order and appears in
    /// messages.
    fn kind(&self) -> ComponentKind;

    /// What the component adds to the key for this file. It returns at once
    /// and never waits for the user, see [`Contribution::Pending`].
    ///
    /// # Errors
    ///
    /// An error of the component itself.
    fn contribute(&self, file: &FileContext<'_>) -> Result<Contribution>;
}

/// The master password as a component. It keeps only the SHA-256 of the
/// password.
#[derive(Debug)]
pub struct PasswordKey(SecretKey<32>);

impl PasswordKey {
    /// Hashes the password. The caller can release the text right after this
    /// (SEC-45).
    #[must_use]
    pub fn new(password: &SecretText) -> Self {
        Self(leave_no_trace(|| {
            sha256_key(&[password.expose().as_bytes()])
        }))
    }
}

impl KeyComponent for PasswordKey {
    fn kind(&self) -> ComponentKind {
        ComponentKind::Password
    }

    fn contribute(&self, _: &FileContext<'_>) -> Result<Contribution> {
        Ok(Contribution::Ready(SecretBytes::copy_of(self.0.expose())?))
    }
}
