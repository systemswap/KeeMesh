//! The encryption of protected values inside the XML document.
//!
//! Its purpose is only that secrets do not lie in the XML parser as readable
//! text; the security of the file does not depend on it. The key stream runs
//! through the whole document: every value continues where the one before it
//! ended.

use core::fmt;

use aes::cipher::{KeyIvInit, StreamCipher};
use chacha20::ChaCha20;
use salsa20::Salsa20;

use super::{
    hash::{sha256_key, sha512_key},
    random::fill_random,
};
use crate::{
    error::{Damage, Error, Result},
    secret::SecretBytes,
};

/// The nonce that the format prescribes for Salsa20.
const SALSA20_NONCE: [u8; 8] = [0xE8, 0x30, 0x09, 0x4B, 0x97, 0x20, 0x5D, 0x2A];

/// An algorithm for the protected values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum InnerStreamAlgorithm {
    /// Salsa20, the usual one in KDBX 3.1.
    Salsa20,
    /// ChaCha20 (RFC 8439), recommended since KDBX 4.
    ChaCha20,
}

impl InnerStreamAlgorithm {
    /// The identifier in the header.
    #[must_use]
    pub fn id(self) -> u32 {
        match self {
            InnerStreamAlgorithm::Salsa20 => 2,
            InnerStreamAlgorithm::ChaCha20 => 3,
        }
    }

    /// The algorithm with this identifier.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownInnerStream`] if there is none.
    pub fn from_id(id: u32) -> Result<Self> {
        match id {
            2 => Ok(InnerStreamAlgorithm::Salsa20),
            3 => Ok(InnerStreamAlgorithm::ChaCha20),
            other => Err(Error::UnknownInnerStream(other)),
        }
    }
}

/// Algorithm and key of the protected values of one file.
#[derive(Debug, PartialEq, Eq)]
pub struct InnerKey {
    algorithm: InnerStreamAlgorithm,
    key: SecretBytes,
}

impl InnerKey {
    /// A key as it was found in a file. The format recommends sizes but
    /// accepts every size, because the key is hashed before it is used.
    pub(crate) fn from_file(algorithm: InnerStreamAlgorithm, key: SecretBytes) -> Self {
        Self { algorithm, key }
    }

    /// The algorithm.
    #[must_use]
    pub fn algorithm(&self) -> InnerStreamAlgorithm {
        self.algorithm
    }

    /// The key as it is stored in the header.
    pub(crate) fn stored(&self) -> &SecretBytes {
        &self.key
    }

    /// The same key once more, for the check of a file that was written with
    /// it. It is never one for another file, see [`NewInnerKey`].
    ///
    /// # Errors
    ///
    /// [`Error::OutOfMemory`].
    pub(crate) fn copy(&self) -> Result<Self> {
        Ok(Self {
            algorithm: self.algorithm,
            key: SecretBytes::copy_of(self.key.expose())?,
        })
    }

    /// The key stream from its beginning, for one pass through the document.
    ///
    /// # Errors
    ///
    /// Never for a key that this program has read or created.
    pub fn stream(&self) -> Result<InnerStream> {
        let key = self.key.expose();
        // The sizes always match: the keys are made of a hash of fixed size.
        let mismatch = |_| Error::Damaged(Damage::InnerStream);
        let cipher = match self.algorithm {
            InnerStreamAlgorithm::Salsa20 => {
                let key = sha256_key(&[key]);
                let cipher = Salsa20::new_from_slices(key.expose(), &SALSA20_NONCE);
                StreamKind::Salsa20(Box::new(cipher.map_err(mismatch)?))
            }
            InnerStreamAlgorithm::ChaCha20 => {
                let hash = sha512_key(&[key]);
                let (key, rest) = hash.expose().split_at(32);
                let nonce = rest.get(..12).unwrap_or_default();
                let cipher = ChaCha20::new_from_slices(key, nonce);
                StreamKind::ChaCha20(Box::new(cipher.map_err(mismatch)?))
            }
        };
        Ok(InnerStream(cipher))
    }
}

/// Size of a new key in bytes, as the format recommends it for ChaCha20.
const NEW_KEY_LEN: usize = 64;

/// A new key for the protected values of a file that is about to be saved.
///
/// It is always one for ChaCha20, whatever the file used before. Salsa20 is
/// only read (KDBX-03).
///
/// The format asks for a new key on every save. This type makes it impossible
/// to forget: it can be made in no other way than from new random numbers,
/// and [`crate::kdbx::save`] takes only this type and uses it up.
#[derive(Debug)]
pub struct NewInnerKey(InnerKey);

impl NewInnerKey {
    /// Draws a new key.
    ///
    /// # Errors
    ///
    /// [`Error::NoRandomNumbers`] if the operating system gives none.
    pub fn generate() -> Result<Self> {
        let mut key = SecretBytes::new();
        key.extend_with_zeros(NEW_KEY_LEN)?;
        fill_random(key.expose_mut())?;
        let algorithm = InnerStreamAlgorithm::ChaCha20;
        Ok(Self(InnerKey { algorithm, key }))
    }

    /// The key stream with which the values of the new document are encrypted.
    ///
    /// # Errors
    ///
    /// Never in practice, see [`InnerKey::stream`].
    pub fn stream(&self) -> Result<InnerStream> {
        self.0.stream()
    }

    /// The key itself.
    pub(crate) fn inner(&self) -> &InnerKey {
        &self.0
    }
}

/// The running key stream of the protected values.
///
/// Encrypting and decrypting are the same operation. The values have to come
/// in the order in which they stand in the document.
pub struct InnerStream(StreamKind);

enum StreamKind {
    Salsa20(Box<Salsa20>),
    ChaCha20(Box<ChaCha20>),
}

impl InnerStream {
    /// Encrypts or decrypts the next value in place.
    ///
    /// # Errors
    ///
    /// [`Damage::InnerStream`] if all values together are longer than the
    /// key stream (256 GiB with ChaCha20).
    pub fn apply(&mut self, value: &mut [u8]) -> Result<()> {
        match &mut self.0 {
            StreamKind::Salsa20(cipher) => cipher.try_apply_keystream(value),
            StreamKind::ChaCha20(cipher) => cipher.try_apply_keystream(value),
        }
        .map_err(|_| Error::Damaged(Damage::InnerStream))
    }
}

impl fmt::Debug for InnerStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("InnerStream(..)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::testing::unhex;
    use aes::cipher::StreamCipherSeek;

    fn from_file(algorithm: InnerStreamAlgorithm, key: &[u8]) -> InnerKey {
        InnerKey::from_file(algorithm, SecretBytes::from(key.to_vec()))
    }

    /// The example of the expansion function in the specification of Salsa20,
    /// section 9, for keys of 32 bytes. Its input `n` is the nonce followed
    /// by the number of the block.
    #[test]
    fn salsa20_example_of_the_specification() {
        let key: Vec<u8> = (1..=16).chain(201..=216).collect();
        let nonce: Vec<u8> = (101..=108).collect();
        let block = u64::from_le_bytes([109, 110, 111, 112, 113, 114, 115, 116]);
        let mut cipher = Salsa20::new_from_slices(&key, &nonce).unwrap();
        cipher.try_seek(u128::from(block) * 64).unwrap();
        let mut out = [0; 64];
        cipher.apply_keystream(&mut out);
        assert_eq!(
            out,
            [
                69, 37, 68, 39, 41, 15, 107, 193, 255, 139, 122, 6, 170, 233, 217, 98, 89, 144,
                182, 106, 21, 51, 200, 65, 239, 49, 222, 34, 215, 114, 40, 126, 104, 197, 7, 225,
                197, 153, 31, 2, 102, 78, 76, 176, 84, 245, 246, 184, 177, 160, 133, 130, 6, 72,
                149, 119, 192, 195, 132, 236, 234, 103, 246, 74
            ]
        );
    }

    /// Set 1, vector 0 of the Salsa20 vectors for keys of 256 bits from the
    /// eSTREAM project.
    #[test]
    fn salsa20_vector_of_estream() {
        let mut key = [0; 32];
        key[0] = 0x80;
        let mut out = [0; 64];
        Salsa20::new_from_slices(&key, &[0; 8])
            .unwrap()
            .apply_keystream(&mut out);
        assert_eq!(
            out.to_vec(),
            unhex(
                "E3BE8FDD8BECA2E3EA8EF9475B29A6E7003951E1097A5C38D23B7A5FAD9F6844
                 B22C97559E2723C7CBBD3FE4FC8D9A0744652A83E72A9C461876AF4D7EF1A117"
            )
        );
    }

    /// The set-up of the keys as the format describes it, written out once
    /// more with the building blocks alone.
    #[test]
    fn keys_are_set_up_as_the_format_says() {
        let stored = [7; 32];
        let mut expected = [0; 100];
        Salsa20::new_from_slices(
            &crate::crypto::sha256(&[&stored]),
            &unhex("E830094B97205D2A"),
        )
        .unwrap()
        .apply_keystream(&mut expected);
        let mut value = [0; 100];
        let mut stream = from_file(InnerStreamAlgorithm::Salsa20, &stored)
            .stream()
            .unwrap();
        stream.apply(&mut value).unwrap();
        assert_eq!(value, expected);

        let stored = [8; 64];
        let hash = sha512_key(&[&stored]);
        let mut expected = [0; 100];
        ChaCha20::new_from_slices(&hash.expose()[..32], &hash.expose()[32..44])
            .unwrap()
            .apply_keystream(&mut expected);
        let mut value = [0; 100];
        let mut stream = from_file(InnerStreamAlgorithm::ChaCha20, &stored)
            .stream()
            .unwrap();
        stream.apply(&mut value).unwrap();
        assert_eq!(value, expected);
    }

    #[test]
    fn values_continue_where_the_last_one_ended() {
        for algorithm in [
            InnerStreamAlgorithm::Salsa20,
            InnerStreamAlgorithm::ChaCha20,
        ] {
            let key = from_file(algorithm, &[9; 40]);
            let mut whole = [0; 200];
            key.stream().unwrap().apply(&mut whole).unwrap();
            let mut parts = [0; 200];
            let mut stream = key.stream().unwrap();
            let (a, rest) = parts.split_at_mut(23);
            let (b, c) = rest.split_at_mut(19);
            for part in [a, b, &mut [], c] {
                stream.apply(part).unwrap();
            }
            assert_eq!(whole, parts);
            let mut again = whole;
            key.stream().unwrap().apply(&mut again).unwrap();
            assert_eq!(again, [0; 200], "encrypting twice gives the value back");
        }
    }

    #[test]
    fn new_keys_are_for_chacha20_and_differ() {
        let a = NewInnerKey::generate().unwrap();
        let b = NewInnerKey::generate().unwrap();
        for key in [&a, &b] {
            assert_eq!(key.inner().algorithm(), InnerStreamAlgorithm::ChaCha20);
            assert_eq!(key.inner().stored().len(), 64);
        }
        assert_ne!(a.inner().stored().expose(), b.inner().stored().expose());
    }

    #[test]
    fn identifiers_are_those_of_the_format() {
        for (algorithm, id) in [
            (InnerStreamAlgorithm::Salsa20, 2),
            (InnerStreamAlgorithm::ChaCha20, 3),
        ] {
            assert_eq!(algorithm.id(), id);
            assert_eq!(InnerStreamAlgorithm::from_id(id), Ok(algorithm));
        }
        for id in [0, 1, 4, u32::MAX] {
            assert_eq!(
                InnerStreamAlgorithm::from_id(id),
                Err(Error::UnknownInnerStream(id))
            );
        }
    }
}
