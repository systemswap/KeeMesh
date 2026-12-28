//! The ciphers of the payload.
//!
//! All of them work in place: the plain text takes the place of the encrypted
//! text and the other way round, so that no second copy of a secret appears.

use aes::{
    Aes256,
    cipher::{
        BlockCipherDecrypt, BlockCipherEncrypt, BlockModeDecrypt, BlockModeEncrypt, KeyInit,
        KeyIvInit, StreamCipher, block_padding::Pkcs7, consts::U16,
    },
};
use chacha20::ChaCha20;
use rayon::prelude::*;
use twofish::Twofish;

use super::threads;
use crate::{
    error::{Damage, Error, Result},
    secret::{SecretBytes, SecretKey},
};

/// Block size of AES and Twofish in bytes.
const BLOCK: usize = 16;

/// What one thread decrypts in one go when several of them share the work.
const PART: usize = 1 << 16;

/// A cipher for the payload of a file (KDBX-03).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Cipher {
    /// AES-256 (FIPS 197) in CBC mode with PKCS #7 padding.
    Aes256,
    /// ChaCha20 (RFC 8439).
    ChaCha20,
    /// Twofish with a key of 256 bits in CBC mode with PKCS #7 padding. Not
    /// part of KeePass itself, but written by other programs.
    Twofish,
}

impl Cipher {
    /// Every cipher this program knows.
    pub const ALL: [Cipher; 3] = [Cipher::Aes256, Cipher::ChaCha20, Cipher::Twofish];

    /// The identifier in the outer header.
    #[must_use]
    pub fn id(self) -> [u8; 16] {
        match self {
            Cipher::Aes256 => *b"\x31\xC1\xF2\xE6\xBF\x71\x43\x50\xBE\x58\x05\x21\x6A\xFC\x5A\xFF",
            Cipher::ChaCha20 => {
                *b"\xD6\x03\x8A\x2B\x8B\x6F\x4C\xB5\xA5\x24\x33\x9A\x31\xDB\xB5\x9A"
            }
            Cipher::Twofish => *b"\xAD\x68\xF2\x9F\x57\x6F\x4B\xB9\xA3\x6A\xD4\x7A\xF9\x65\x34\x6C",
        }
    }

    /// The cipher with this identifier.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownCipher`] if there is none.
    pub fn from_id(id: [u8; 16]) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|cipher| cipher.id() == id)
            .ok_or(Error::UnknownCipher(id))
    }

    /// Size of the initialisation vector or nonce in bytes.
    #[must_use]
    pub fn iv_len(self) -> usize {
        match self {
            Cipher::Aes256 | Cipher::Twofish => 16,
            Cipher::ChaCha20 => 12,
        }
    }

    /// Decrypts `data` in place and removes the padding.
    ///
    /// # Errors
    ///
    /// [`Damage::Padding`] if the length or the padding is not right.
    pub(crate) fn decrypt(
        self,
        key: &SecretKey<32>,
        iv: &[u8],
        data: &mut SecretBytes,
    ) -> Result<()> {
        match self {
            Cipher::Aes256 => decrypt_cbc::<Aes256>(key, iv, data),
            Cipher::Twofish => decrypt_cbc_in_parts::<Twofish>(key, iv, data),
            Cipher::ChaCha20 => apply_chacha20(key, iv, data.expose_mut()),
        }
    }

    /// Pads and encrypts `data` in place.
    pub(crate) fn encrypt(
        self,
        key: &SecretKey<32>,
        iv: &[u8],
        data: &mut SecretBytes,
    ) -> Result<()> {
        match self {
            Cipher::Aes256 => encrypt_cbc::<Aes256>(key, iv, data),
            Cipher::Twofish => encrypt_cbc::<Twofish>(key, iv, data),
            Cipher::ChaCha20 => apply_chacha20(key, iv, data.expose_mut()),
        }
    }

    /// Decrypts only the first 32 bytes of `data`.
    ///
    /// KDBX 3.1 proves the right key with the first bytes of the decrypted
    /// payload. With a wrong key the padding at the end is almost always
    /// wrong as well, so the start has to be looked at before anything else;
    /// otherwise a wrong password would be reported as a damaged file.
    ///
    /// # Errors
    ///
    /// [`Damage::Padding`] if `data` is shorter than 32 bytes.
    pub(crate) fn decrypt_start(
        self,
        key: &SecretKey<32>,
        iv: &[u8],
        data: &[u8],
    ) -> Result<SecretKey<32>> {
        let start = data.get(..32).ok_or(Error::Damaged(Damage::Padding))?;
        let mut start = SecretKey::copy_of(start).ok_or(Error::Damaged(Damage::Padding))?;
        match self {
            Cipher::Aes256 => decrypt_blocks::<Aes256>(key, iv, start.expose_mut())?,
            Cipher::Twofish => decrypt_blocks::<Twofish>(key, iv, start.expose_mut())?,
            Cipher::ChaCha20 => apply_chacha20(key, iv, start.expose_mut())?,
        }
        Ok(start)
    }
}

/// The header reader has checked the size of the initialisation vector. If it
/// were wrong all the same, the file could not be decrypted.
fn wrong_size<E>(_: E) -> Error {
    Error::Damaged(Damage::Padding)
}

fn decrypt_cbc<C>(key: &SecretKey<32>, iv: &[u8], data: &mut SecretBytes) -> Result<()>
where
    C: BlockCipherDecrypt<BlockSize = U16> + KeyInit,
{
    let len = cbc::Decryptor::<C>::new_from_slices(key.expose(), iv)
        .map_err(wrong_size)?
        .decrypt_padded::<Pkcs7>(data.expose_mut())
        .map_err(wrong_size)?
        .len();
    data.truncate(len);
    Ok(())
}

/// Decrypts with several threads. In CBC mode a block needs only the encrypted
/// block before it, so the data can be cut anywhere between two blocks.
///
/// This is for Twofish: its library computes without tables and manages less
/// than 3 MiB per second. Encrypting has to go one block after the other.
fn decrypt_cbc_in_parts<C>(key: &SecretKey<32>, iv: &[u8], data: &mut SecretBytes) -> Result<()>
where
    C: BlockCipherDecrypt<BlockSize = U16> + KeyInit,
{
    // The last part, which is never empty, is left to the library: it has the
    // padding.
    let front = data.len().saturating_sub(1) / PART * PART;
    if front == 0 {
        return decrypt_cbc::<C>(key, iv, data);
    }
    // What stands before each part is needed after it has been overwritten.
    let (parts, _) = data.expose().as_chunks::<PART>();
    let ends = parts.iter().filter_map(|part| part.last_chunk::<BLOCK>());
    let before: Vec<Vec<u8>> = [iv.to_vec()]
        .into_iter()
        .chain(ends.map(|end| end.to_vec()))
        .collect();
    let last_before = before
        .get(front / PART)
        .ok_or(Error::Damaged(Damage::Padding))?;
    let mut last = SecretBytes::copy_of(data.expose().get(front..).unwrap_or_default())?;
    decrypt_cbc::<C>(key, last_before, &mut last)?;

    let parts = data.expose_mut().get_mut(..front).unwrap_or_default();
    threads::share(front / PART, || {
        let parts = parts.par_chunks_mut(PART).zip(&before);
        parts.try_for_each(|(part, before)| decrypt_blocks::<C>(key, before, part))
    })??;
    data.truncate(front);
    data.extend(last.expose())
}

fn decrypt_blocks<C>(key: &SecretKey<32>, iv: &[u8], data: &mut [u8]) -> Result<()>
where
    C: BlockCipherDecrypt<BlockSize = U16> + KeyInit,
{
    let mut cipher = cbc::Decryptor::<C>::new_from_slices(key.expose(), iv).map_err(wrong_size)?;
    let (blocks, rest) = aes::cipher::Array::slice_as_chunks_mut(data);
    if !rest.is_empty() {
        return Err(Error::Damaged(Damage::Padding));
    }
    cipher.decrypt_blocks(blocks);
    Ok(())
}

fn encrypt_cbc<C>(key: &SecretKey<32>, iv: &[u8], data: &mut SecretBytes) -> Result<()>
where
    C: BlockCipherEncrypt<BlockSize = U16> + KeyInit,
{
    let len = data.len();
    // PKCS #7 always adds between one and sixteen bytes.
    data.extend_with_zeros(BLOCK - len % BLOCK)?;
    cbc::Encryptor::<C>::new_from_slices(key.expose(), iv)
        .map_err(wrong_size)?
        .encrypt_padded::<Pkcs7>(data.expose_mut(), len)
        .map_err(wrong_size)?;
    Ok(())
}

fn apply_chacha20(key: &SecretKey<32>, iv: &[u8], data: &mut [u8]) -> Result<()> {
    ChaCha20::new_from_slices(key.expose(), iv)
        .map_err(wrong_size)?
        .try_apply_keystream(data)
        .map_err(wrong_size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::testing::unhex;

    fn key(hex: &str) -> SecretKey<32> {
        SecretKey::copy_of(&unhex(hex)).unwrap()
    }

    fn encrypt(cipher: Cipher, key: &SecretKey<32>, iv: &[u8], plain: &[u8]) -> Vec<u8> {
        let mut data = SecretBytes::from(plain.to_vec());
        cipher.encrypt(key, iv, &mut data).unwrap();
        data.expose().to_vec()
    }

    #[test]
    fn identifiers_are_those_of_the_format() {
        let ids = [
            "31C1F2E6BF714350BE5805216AFC5AFF",
            "D6038A2B8B6F4CB5A524339A31DBB59A",
            "AD68F29F576F4BB9A36AD47AF965346C",
        ];
        for (cipher, id) in Cipher::ALL.into_iter().zip(ids) {
            assert_eq!(cipher.id().to_vec(), unhex(id));
            assert_eq!(Cipher::from_id(cipher.id()), Ok(cipher));
        }
        assert_eq!(Cipher::from_id([7; 16]), Err(Error::UnknownCipher([7; 16])));
    }

    /// FIPS 197, appendix C.3: a single block. With an initialisation vector
    /// of zeros the first block of CBC is the plain block cipher.
    #[test]
    fn aes_256_example_of_fips_197() {
        let key = key("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f");
        let plain = unhex("00112233445566778899aabbccddeeff");
        let out = encrypt(Cipher::Aes256, &key, &[0; 16], &plain);
        assert_eq!(out[..16], unhex("8ea2b7ca516745bfeafc49904b496089"));
    }

    /// NIST SP 800-38A, F.2.5 and F.2.6 (CBC-AES256). The vectors have no
    /// padding, so one more block follows here.
    #[test]
    fn aes_256_cbc_vectors_of_sp_800_38a() {
        let key = key("603deb1015ca71be2b73aef0857d77811f352c073b6108d72d9810a30914dff4");
        let iv = unhex("000102030405060708090a0b0c0d0e0f");
        let plain = unhex(
            "6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e51
             30c81c46a35ce411e5fbc1191a0a52eff69f2445df4f9b17ad2b417be66c3710",
        );
        let secret = unhex(
            "f58c4c04d6e5f1ba779eabfb5f7bfbd69cfc4e967edb808d679f777bc6702c7d
             39f23369a9d9bacfa530e26304231461b2eb05e2c39be9fcda6c19078c6a9d1b",
        );
        let out = encrypt(Cipher::Aes256, &key, &iv, &plain);
        assert_eq!(out.len(), 80);
        assert_eq!(out[..64], secret);
        let start = Cipher::Aes256.decrypt_start(&key, &iv, &secret).unwrap();
        assert_eq!(start.expose()[..], plain[..32]);
    }

    /// Known answers from the submission of Twofish: two keys of 256 bits and
    /// step 49 of the table test. The second plain block equals the first
    /// encrypted one, so CBC has to give the same answer twice.
    #[test]
    fn twofish_known_answers() {
        let zero = "00000000000000000000000000000000";
        let cases = [
            (
                format!("{zero}{zero}"),
                zero,
                "57FF739D4DC92C1BD7FC01700CC8216F",
            ),
            (
                "0123456789ABCDEFFEDCBA987654321000112233445566778899AABBCCDDEEFF".into(),
                zero,
                "37527BE0052334B89F0CFCCAE87CFA20",
            ),
        ];
        for (hex, plain, secret) in cases {
            let twice = [unhex(plain), unhex(secret)].concat();
            let out = encrypt(Cipher::Twofish, &key(&hex), &[0; 16], &twice);
            assert_eq!(out[..32], unhex(secret).repeat(2));
        }

        // The table test feeds every answer into the next key and text.
        let (mut key, mut plain) = (SecretKey::<32>::zeroed(), vec![0; 16]);
        for _ in 1..49 {
            let answer = encrypt(Cipher::Twofish, &key, &[0; 16], &plain)[..16].to_vec();
            key.expose_mut().copy_within(..16, 16);
            key.expose_mut()[..16].copy_from_slice(&plain);
            plain = answer;
        }
        assert_eq!(
            encrypt(Cipher::Twofish, &key, &[0; 16], &plain)[..16],
            unhex("37FE26FF1CF66175F5DDF4C33B97A205")
        );
    }

    /// RFC 8439, A.1 (block 0) and 2.4.2 (from block 1 on).
    #[test]
    fn chacha20_vectors_of_rfc_8439() {
        let out = encrypt(Cipher::ChaCha20, &SecretKey::zeroed(), &[0; 12], &[0; 64]);
        assert_eq!(
            out,
            unhex(
                "76b8e0ada0f13d90405d6ae55386bd28bdd219b8a08ded1aa836efcc8b770dc7
                 da41597c5157488d7724e03fb8d84a376a43b8f41518a11cc387b669b2ee6586"
            )
        );

        let key = key("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f");
        let mut plain = vec![0; 64];
        plain.extend(
            b"Ladies and Gentlemen of the class of '99: If I could offer you \
              only one tip for the future, sunscreen would be it.",
        );
        let out = encrypt(
            Cipher::ChaCha20,
            &key,
            &unhex("000000000000004a00000000"),
            &plain,
        );
        assert_eq!(
            out[64..],
            unhex(
                "6e2e359a2568f98041ba0728dd0d6981e97e7aec1d4360c20a27afccfd9fae0b
                 f91b65c5524733ab8f593dabcd62b3571639d624e65152ab8f530c359f0861d8
                 07ca0dbf500d6a6156a38e088a22b65e52bc514d16ccf806818ce91ab7793736
                 5af90bbf74a35be6b40b8eedf2785e42874d"
            )
        );
    }

    #[test]
    fn every_length_comes_back() {
        let key = key("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f");
        for cipher in Cipher::ALL {
            let iv = vec![9; cipher.iv_len()];
            for len in 0..70usize {
                let plain: Vec<u8> = (0..len as u8).collect();
                let secret = encrypt(cipher, &key, &iv, &plain);
                if cipher == Cipher::ChaCha20 {
                    assert_eq!(secret.len(), len);
                } else {
                    assert_eq!(secret.len(), (len / 16 + 1) * 16);
                }
                let mut data = SecretBytes::from(secret);
                cipher.decrypt(&key, &iv, &mut data).unwrap();
                assert_eq!(data.expose(), plain);
            }
        }
    }

    /// Several threads give the same as one, and find the same problems.
    #[test]
    fn decrypting_in_parts() {
        let key = key("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f");
        let iv = [9; 16];
        for len in [
            PART - 1,
            PART,
            PART + 1,
            2 * PART - 16,
            2 * PART,
            5 * PART + 7,
        ] {
            let plain: Vec<u8> = (0..len).map(|i| (i * i / 7) as u8).collect();
            let secret = encrypt(Cipher::Twofish, &key, &iv, &plain);
            let mut data = SecretBytes::from(secret.clone());
            Cipher::Twofish.decrypt(&key, &iv, &mut data).unwrap();
            assert!(data.expose() == plain, "{len}");

            let damaged = Err(Error::Damaged(Damage::Padding));
            for wrong in [&secret[..secret.len() - 1], &secret[..secret.len() - 16]] {
                let mut data = SecretBytes::from(wrong.to_vec());
                assert_eq!(Cipher::Twofish.decrypt(&key, &iv, &mut data), damaged);
            }
            let mut data = SecretBytes::from(secret);
            let result = Cipher::Twofish.decrypt(&key, &[9; 15], &mut data);
            assert_eq!(result, damaged);
        }
    }

    #[test]
    fn wrong_lengths_and_paddings_are_errors() {
        let key = SecretKey::zeroed();
        let damaged = Err(Error::Damaged(Damage::Padding));
        for cipher in [Cipher::Aes256, Cipher::Twofish] {
            for len in [0, 1, 15, 17, 31] {
                let mut data = SecretBytes::from(vec![1; len]);
                assert_eq!(cipher.decrypt(&key, &[0; 16], &mut data), damaged);
            }
            // Zeros, encrypted without padding, end with an impossible one.
            let secret = encrypt(cipher, &key, &[0; 16], &[0; 32]);
            let mut data = SecretBytes::from(secret[..32].to_vec());
            assert_eq!(cipher.decrypt(&key, &[0; 16], &mut data), damaged);
            for iv in [0, 12, 15, 17] {
                let mut data = SecretBytes::from(vec![1; 16]);
                assert_eq!(cipher.decrypt(&key, &vec![0; iv], &mut data), damaged);
            }
        }
        for cipher in Cipher::ALL {
            let iv = vec![0; cipher.iv_len()];
            assert!(cipher.decrypt_start(&key, &iv, &[0; 31]).is_err());
        }
    }
}
