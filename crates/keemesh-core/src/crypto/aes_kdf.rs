//! AES-KDF: the key is encrypted again and again with AES-256.

use aes::{
    Aes256,
    cipher::{Array, BlockCipherEncrypt, KeyInit},
};

use super::{AesKdf, Control, Progress, hash::sha256_key};
use crate::{
    error::{Error, Result},
    secret::SecretKey,
};

/// Rounds between two looks at the control handle. Few enough to react at
/// once, even without special instructions for AES, and enough that looking
/// costs nothing.
const STEP: u64 = 1 << 16;

/// Encrypts both halves of the key independently, `rounds` times each, and
/// hashes the result.
pub(super) fn derive(
    params: &AesKdf,
    composite: &SecretKey<32>,
    control: &dyn Control,
) -> Result<SecretKey<32>> {
    let cipher = Aes256::new((&params.salt).into());
    let mut key = SecretKey::<32>::zeroed();
    key.expose_mut().copy_from_slice(composite.expose());

    let mut done = 0;
    while done < params.rounds {
        if control.is_cancelled() {
            return Err(Error::Cancelled);
        }
        control.progress(Progress::Rounds {
            done,
            total: params.rounds,
        });
        let step = STEP.min(params.rounds - done);
        let (blocks, _) = Array::slice_as_chunks_mut(key.expose_mut());
        for _ in 0..step {
            cipher.encrypt_blocks(blocks);
        }
        done += step;
    }
    control.progress(Progress::Rounds {
        done,
        total: params.rounds,
    });
    Ok(sha256_key(&[key.expose()]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::{NoControl, sha256, testing::unhex};
    use std::cell::{Cell, RefCell};

    fn params(rounds: u64) -> AesKdf {
        let salt = unhex("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f");
        AesKdf {
            salt: salt.try_into().unwrap(),
            rounds,
        }
    }

    /// There is no published vector for AES-KDF. With one round it is the
    /// block cipher on both halves, for which FIPS 197 has an example; every
    /// further round repeats that step.
    #[test]
    fn repeats_the_block_cipher() {
        let plain = unhex("00112233445566778899aabbccddeeff").repeat(2);
        let secret = unhex("8ea2b7ca516745bfeafc49904b496089").repeat(2);
        let composite = SecretKey::copy_of(&plain).unwrap();
        let key = |rounds| {
            derive(&params(rounds), &composite, &NoControl)
                .unwrap()
                .expose()
                .to_vec()
        };
        assert_eq!(key(0), sha256(&[&plain]));
        assert_eq!(key(1), sha256(&[&secret]));
        let once = SecretKey::copy_of(&secret).unwrap();
        let rest = derive(&params(STEP + 4), &once, &NoControl).unwrap();
        assert_eq!(key(STEP + 5), rest.expose());
    }

    struct Watch {
        seen: RefCell<Vec<(u64, u64)>>,
        cancel_after: usize,
        asked: Cell<usize>,
    }

    impl Control for Watch {
        fn is_cancelled(&self) -> bool {
            self.asked.set(self.asked.get() + 1);
            self.asked.get() > self.cancel_after
        }

        fn progress(&self, progress: Progress) {
            match progress {
                Progress::Rounds { done, total } => self.seen.borrow_mut().push((done, total)),
                Progress::Running => panic!("AES-KDF knows how far it is"),
            }
        }
    }

    fn watch(cancel_after: usize) -> Watch {
        Watch {
            seen: RefCell::default(),
            cancel_after,
            asked: Cell::new(0),
        }
    }

    #[test]
    fn shows_progress() {
        let control = watch(usize::MAX);
        let total = 2 * STEP + 1;
        derive(&params(total), &SecretKey::zeroed(), &control).unwrap();
        let steps = [0, STEP, 2 * STEP, total].map(|done| (done, total));
        assert_eq!(control.seen.into_inner(), steps);
    }

    #[test]
    fn stops_soon_after_a_cancellation() {
        let control = watch(3);
        let result = derive(&params(u64::MAX), &SecretKey::zeroed(), &control);
        assert_eq!(result.unwrap_err(), Error::Cancelled);
        assert_eq!(control.seen.into_inner().len(), 3);
    }
}
