//! The cryptographic building blocks of the KDBX format.
//!
//! This is the only module that uses the cryptographic libraries (ARC-09).
//! Everything here is a thin layer over an established implementation; no
//! algorithm is written in this crate. The tests of each part compare it with
//! the published test vectors (TEST-04).

mod aes_kdf;
mod argon2_kdf;
mod cipher;
mod hash;
mod inner_stream;
mod kdf;
mod random;
mod threads;

pub use cipher::Cipher;
pub use inner_stream::{InnerKey, InnerStream, InnerStreamAlgorithm, NewInnerKey};
pub use kdf::{
    AesKdf, Argon2, Argon2Variant, Argon2Version, Control, KdfParams, NoControl, Progress,
    derive_key,
};

pub(crate) use hash::{
    CodeHash, CommonStart, code_hmac, hmac_sha256, hmac_sha256_matches, sha256, sha256_key,
    sha512_key,
};
pub(crate) use random::{random_bytes, random_key};

#[cfg(test)]
pub(crate) mod testing {
    /// Reads a hexadecimal test vector. White space is allowed.
    pub(crate) fn unhex(text: &str) -> Vec<u8> {
        let digits: Vec<u32> = text
            .chars()
            .filter(|c| !c.is_whitespace())
            .map(|c| c.to_digit(16).expect("test vector"))
            .collect();
        assert_eq!(digits.len() % 2, 0);
        digits
            .chunks(2)
            .map(|pair| (pair[0] * 16 + pair[1]) as u8)
            .collect()
    }
}
