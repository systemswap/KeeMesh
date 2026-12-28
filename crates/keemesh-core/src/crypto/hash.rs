//! SHA-256, SHA-512 (FIPS 180-4) and HMAC-SHA-256 (RFC 2104).

use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256, Sha512};

use crate::secret::SecretKey;

/// SHA-256 of the parts one after the other, for data that is not secret.
pub(crate) fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update(part);
    }
    hash.finalize().into()
}

/// SHA-256 of the parts one after the other, for a result that is a key.
pub(crate) fn sha256_key(parts: &[&[u8]]) -> SecretKey<32> {
    let mut key = SecretKey::zeroed();
    let mut hash = Sha256::new();
    for part in parts {
        hash.update(part);
    }
    hash.finalize_into(key.expose_mut().into());
    key
}

/// SHA-512 of the parts one after the other, for a result that is a key.
pub(crate) fn sha512_key(parts: &[&[u8]]) -> SecretKey<64> {
    let mut key = SecretKey::zeroed();
    let mut hash = Sha512::new();
    for part in parts {
        hash.update(part);
    }
    hash.finalize_into(key.expose_mut().into());
    key
}

fn hmac(key: &SecretKey<64>, parts: &[&[u8]]) -> Hmac<Sha256> {
    // 64 bytes are the block size of SHA-256: such a key is used as it is.
    let mut mac = Hmac::<Sha256>::new(key.expose().into());
    for part in parts {
        mac.update(part);
    }
    mac
}

/// HMAC-SHA-256 of the parts one after the other.
pub(crate) fn hmac_sha256(key: &SecretKey<64>, parts: &[&[u8]]) -> [u8; 32] {
    hmac(key, parts).finalize().into_bytes().into()
}

/// Whether `tag` is the HMAC-SHA-256 of the parts. The comparison takes the
/// same time wherever the first difference lies.
pub(crate) fn hmac_sha256_matches(key: &SecretKey<64>, parts: &[&[u8]], tag: &[u8]) -> bool {
    hmac(key, parts).verify_slice(tag).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::testing::unhex;

    /// The examples NIST publishes for FIPS 180-4.
    #[test]
    fn sha2_examples() {
        let long = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
        let cases: [(&[u8], &str); 3] = [
            (
                b"abc",
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
            (
                long,
                "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
            ),
            (
                b"",
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            ),
        ];
        for (message, digest) in cases {
            assert_eq!(sha256(&[message]).to_vec(), unhex(digest));
            assert_eq!(sha256_key(&[message]).expose().to_vec(), unhex(digest));
        }
        assert_eq!(sha256(&[b"a", b"", b"bc"]), sha256(&[b"abc"]));

        let digest = "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a
                      2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f";
        assert_eq!(sha512_key(&[b"abc"]).expose().to_vec(), unhex(digest));
        assert_eq!(sha512_key(&[b"a", b"bc"]).expose().to_vec(), unhex(digest));
    }

    /// RFC 4231. Keys shorter than a block are filled with zeros by the
    /// definition of HMAC, so the vectors also hold for keys of 64 bytes.
    #[test]
    fn hmac_vectors_of_rfc_4231() {
        let cases: [(&[u8], &[u8], &str); 4] = [
            (
                &[0x0b; 20],
                b"Hi There",
                "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7",
            ),
            (
                b"Jefe",
                b"what do ya want for nothing?",
                "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843",
            ),
            (
                &[0xaa; 20],
                &[0xdd; 50],
                "773ea91e36800e46854db8ebd09181a72959098b3ef8c122d9635514ced565fe",
            ),
            (
                &[
                    1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22,
                    23, 24, 25,
                ],
                &[0xcd; 50],
                "82558a389a443c0ea4cc819899f2083a85f0faa3e578f8077a2e3ff46729665b",
            ),
        ];
        for (short, message, tag) in cases {
            let mut key = SecretKey::<64>::zeroed();
            key.expose_mut()[..short.len()].copy_from_slice(short);
            assert_eq!(hmac_sha256(&key, &[message]).to_vec(), unhex(tag));
            assert!(hmac_sha256_matches(&key, &[message], &unhex(tag)));
        }
    }

    #[test]
    fn hmac_comparison_notices_every_changed_bit() {
        let key = SecretKey::<64>::zeroed();
        let tag = hmac_sha256(&key, &[b"message"]);
        for bit in 0..256 {
            let mut other = tag;
            other[bit / 8] ^= 1 << (bit % 8);
            assert!(!hmac_sha256_matches(&key, &[b"message"], &other));
        }
        assert!(!hmac_sha256_matches(&key, &[b"message"], &tag[..31]));
        assert!(!hmac_sha256_matches(&key, &[b"message"], &[]));
    }
}
