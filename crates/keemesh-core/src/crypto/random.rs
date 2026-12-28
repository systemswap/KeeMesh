//! Random numbers from the operating system.

use crate::{
    error::{Error, Result},
    secret::SecretKey,
};

/// `N` random bytes, for values that are not secret.
pub(crate) fn random_bytes<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    fill_random(&mut bytes)?;
    Ok(bytes)
}

/// A new random key.
pub(crate) fn random_key<const N: usize>() -> Result<SecretKey<N>> {
    let mut key = SecretKey::zeroed();
    fill_random(key.expose_mut())?;
    Ok(key)
}

/// Fills `target` in place, for random numbers that are secret.
pub(super) fn fill_random(target: &mut [u8]) -> Result<()> {
    getrandom::fill(target).map_err(|_| Error::NoRandomNumbers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_draws_differ() {
        let (a, b) = (random_bytes::<32>().unwrap(), random_bytes::<32>().unwrap());
        assert_ne!(a, b);
        assert_ne!(a, [0; 32]);
    }
}
