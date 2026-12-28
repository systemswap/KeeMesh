//! From the composite key to the keys of a single file.

use core::fmt;

use crate::{
    crypto::{Control, KdfParams, derive_key, sha256, sha256_key, sha512_key},
    error::Result,
    key::{CompositeKey, FileContext},
    secret::SecretKey,
    stack::leave_no_trace,
};

/// The number that stands for the outer header where otherwise the number of
/// a block goes in.
const HEADER_INDEX: u64 = u64::MAX;

/// The result of the key derivation, together with the salt and the
/// parameters it belongs to.
///
/// With it, further files with the same salt and the same parameters open
/// without another derivation, for example a newer state of the same
/// database (KDBX-13a).
pub struct TransformedKey {
    kdf: KdfParams,
    key: SecretKey<32>,
}

impl TransformedKey {
    /// Runs the key derivation. This is the expensive step, see
    /// [`crate::crypto::derive_key`] for progress and cancellation.
    ///
    /// The parameters are used as they are. For a file,
    /// [`super::LockedFile::derive_key`] checks them against the limits first.
    ///
    /// # Errors
    ///
    /// The errors of [`CompositeKey::combine`] and
    /// [`crate::crypto::derive_key`].
    pub fn derive(kdf: &KdfParams, key: &CompositeKey, control: &dyn Control) -> Result<Self> {
        kdf.validate()?;
        let key = leave_no_trace(|| {
            let composite = key.combine(&FileContext::new(kdf.salt()))?;
            derive_key(kdf, &composite, control)
        })?;
        Ok(Self {
            kdf: kdf.copy()?,
            key,
        })
    }

    /// The salt and the parameters the key belongs to.
    #[must_use]
    pub fn kdf(&self) -> &KdfParams {
        &self.kdf
    }

    /// Whether the key belongs to this salt and these parameters. It can
    /// still be the wrong one, if it was derived from another password.
    #[must_use]
    pub fn fits(&self, kdf: &KdfParams) -> bool {
        self.kdf == *kdf
    }

    /// What [`super::Settings`] remember of the key that belongs to them.
    pub(super) fn mark(&self) -> KeyMark {
        KeyMark(sha256(&[KEY_MARK, self.key.expose()]))
    }

    /// The key of the cipher for the payload.
    pub(super) fn payload_key(&self, master_seed: &[u8; 32]) -> SecretKey<32> {
        sha256_key(&[master_seed, self.key.expose()])
    }

    /// The keys that authenticate header and blocks in KDBX 4.
    pub(super) fn hmac_keys(&self, master_seed: &[u8; 32]) -> HmacKeys {
        HmacKeys(sha512_key(&[master_seed, self.key.expose(), &[1]]))
    }
}

impl fmt::Debug for TransformedKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TransformedKey")
            .field("kdf", &self.kdf)
            .finish_non_exhaustive()
    }
}

/// Separates the hash in a [`KeyMark`] from all others of the same key.
const KEY_MARK: &[u8] = b"KeeMesh: key that belongs to these settings\0";

/// Tells one key from another without being the key.
///
/// It is a hash of the key and never leaves the memory. Whoever has it could
/// try passwords with it, but with the file as well.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct KeyMark([u8; 32]);

impl fmt::Debug for KeyMark {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("KeyMark(..)")
    }
}

/// The source of the keys for the HMACs of one file.
pub(super) struct HmacKeys(SecretKey<64>);

impl HmacKeys {
    pub(super) fn header(&self) -> SecretKey<64> {
        self.block(HEADER_INDEX)
    }

    /// Every block has a key of its own, so blocks cannot change places.
    pub(super) fn block(&self, index: u64) -> SecretKey<64> {
        sha512_key(&[&index.to_le_bytes(), self.0.expose()])
    }

    #[cfg(test)]
    pub(super) fn for_test() -> Self {
        Self(sha512_key(&[b"test"]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        crypto::{AesKdf, NoControl},
        error::Error,
        key::{ComponentKind, Contribution, KeyComponent, PasswordKey},
        secret::{SecretBytes, SecretText},
    };

    fn kdf(salt: u8, rounds: u64) -> KdfParams {
        KdfParams::Aes(AesKdf {
            salt: [salt; 32],
            rounds,
        })
    }

    #[test]
    fn a_key_fits_only_its_salt_and_parameters() {
        let password = SecretText::from("correct horse".to_owned());
        let composite = CompositeKey::new(vec![Box::new(PasswordKey::new(&password))]).unwrap();
        let key = TransformedKey::derive(&kdf(1, 10), &composite, &NoControl).unwrap();
        assert!(key.fits(&kdf(1, 10)));
        assert!(!key.fits(&kdf(2, 10)));
        assert!(!key.fits(&kdf(1, 11)));
        assert_eq!(key.kdf(), &kdf(1, 10));
    }

    #[test]
    fn debug_output_shows_no_key() {
        let key = TransformedKey {
            kdf: kdf(1, 10),
            key: SecretKey::copy_of(&[171; 32]).unwrap(),
        };
        let text = format!("{key:?}");
        assert!(text.contains("rounds: 10"));
        assert!(!text.contains("171"));
    }

    /// Answers a challenge like a hardware key does.
    struct Token;

    impl KeyComponent for Token {
        fn kind(&self) -> ComponentKind {
            ComponentKind::Provider
        }

        fn contribute(&self, file: &FileContext<'_>) -> crate::Result<Contribution> {
            match file.salt() {
                [1, ..] => Ok(Contribution::Ready(SecretBytes::copy_of(file.salt())?)),
                [2, ..] => Ok(Contribution::Pending),
                _ => Ok(Contribution::Missing),
            }
        }
    }

    #[test]
    fn components_get_the_salt_of_the_file() {
        let composite = CompositeKey::new(vec![Box::new(Token)]).unwrap();
        let derive = |salt| TransformedKey::derive(&kdf(salt, 1), &composite, &NoControl);
        assert!(derive(1).is_ok());
        assert_eq!(
            derive(2).err(),
            Some(Error::KeyComponentPending(ComponentKind::Provider))
        );
        assert_eq!(
            derive(3).err(),
            Some(Error::KeyComponentMissing(ComponentKind::Provider))
        );
    }

    #[test]
    fn every_block_has_its_own_key() {
        let keys = HmacKeys::for_test();
        assert_ne!(keys.block(0).expose(), keys.block(1).expose());
        assert_eq!(keys.header().expose(), keys.block(u64::MAX).expose());
    }
}
