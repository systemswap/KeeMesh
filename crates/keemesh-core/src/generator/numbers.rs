//! Random numbers below a bound, every one equally likely.

use super::GeneratorProblem;
use crate::{
    crypto::random_key,
    error::{Error, Result},
    secret::SecretKey,
};

/// Random bytes that are fetched at once. They decide about the password and
/// are overwritten like it.
const BLOCK: usize = 256;

/// Bytes for one number.
const SIZE: usize = 4;

/// Numbers from the random numbers of the operating system.
pub(super) struct Numbers {
    block: SecretKey<BLOCK>,
    /// How many bytes of the block are used up.
    used: usize,
    fetch: fn() -> Result<SecretKey<BLOCK>>,
}

impl Numbers {
    pub(super) fn new() -> Self {
        Self::from_source(random_key)
    }

    /// Numbers from another source, for the tests.
    pub(super) fn from_source(fetch: fn() -> Result<SecretKey<BLOCK>>) -> Self {
        Self {
            block: SecretKey::zeroed(),
            used: BLOCK,
            fetch,
        }
    }

    /// A random number of 32 bits. No byte is used twice.
    fn next(&mut self) -> Result<u32> {
        loop {
            let rest = self.block.expose().get(self.used..);
            if let Some(bytes) = rest.and_then(<[u8]>::first_chunk::<SIZE>) {
                let number = u32::from_le_bytes(*bytes);
                self.used = self.used.saturating_add(SIZE);
                return Ok(number);
            }
            self.block = (self.fetch)()?;
            self.used = 0;
        }
    }

    /// A number from zero to `len - 1`, for a place in a list.
    ///
    /// The remainder of a division alone would prefer small numbers, because
    /// 2³² is in general no multiple of `len`. Numbers from the largest
    /// multiple on are therefore thrown away and drawn anew. They are less
    /// than half of all, so two draws are enough on average.
    pub(super) fn below(&mut self, len: usize) -> Result<usize> {
        const ALL: u64 = 1 << 32;
        let none = Error::Generator(GeneratorProblem::NoCharacters);
        // No list of characters has more than the 21 bits of Unicode.
        let len = u32::try_from(len).ok().filter(|len| *len > 0).ok_or(none)?;
        let usable = ALL - ALL % u64::from(len);
        loop {
            let number = self.next()?;
            if u64::from(number) < usable {
                return Ok(usize::try_from(number % len).unwrap_or(usize::MAX));
            }
        }
    }

    /// One of the characters.
    pub(super) fn pick(&mut self, characters: &[char]) -> Result<char> {
        let index = self.below(characters.len())?;
        let found = characters.get(index).copied();
        found.ok_or(Error::Generator(GeneratorProblem::NoCharacters))
    }

    /// Brings the characters into a random order, every order equally likely
    /// (the method of Fisher and Yates).
    pub(super) fn shuffle(&mut self, characters: &mut [char]) -> Result<()> {
        for open in (2..=characters.len()).rev() {
            let index = self.below(open)?;
            characters.swap(index, open - 1);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A block with the numbers 0, 1, 2 … for the tests.
    fn counting() -> Result<SecretKey<BLOCK>> {
        let mut block = SecretKey::zeroed();
        for (number, bytes) in (0u32..).zip(block.expose_mut().chunks_mut(SIZE)) {
            bytes.copy_from_slice(&number.to_le_bytes());
        }
        Ok(block)
    }

    /// The largest numbers first: 2³² - 1, 2³² - 2, …
    fn counting_down() -> Result<SecretKey<BLOCK>> {
        let mut block = SecretKey::zeroed();
        for (number, bytes) in (0u32..).zip(block.expose_mut().chunks_mut(SIZE)) {
            bytes.copy_from_slice(&(u32::MAX - number).to_le_bytes());
        }
        Ok(block)
    }

    #[test]
    fn numbers_beyond_the_last_multiple_are_thrown_away() {
        // 2³² = 7 · 613566756 + 4: the last four numbers are not used, and
        // the one before them is a multiple of seven minus one.
        let mut numbers = Numbers::from_source(counting_down);
        assert_eq!(numbers.below(7), Ok(6));
        assert_eq!(numbers.used, 5 * SIZE);
        assert_eq!(numbers.below(7), Ok(5));
        // For a power of two every number is used.
        let mut numbers = Numbers::from_source(counting_down);
        assert_eq!(numbers.below(8), Ok(7));
        assert_eq!(numbers.used, SIZE);
        assert_eq!(numbers.below(1), Ok(0));
        // More than half of all: only the first multiple is used.
        let mut numbers = Numbers::from_source(counting);
        assert_eq!(numbers.below((1 << 31) + 1), Ok(0));
        assert_eq!(numbers.below((1 << 31) + 1), Ok(1));
    }

    #[test]
    fn a_used_up_block_is_replaced() {
        let mut numbers = Numbers::from_source(counting);
        let drawn: Vec<_> = (0..130).map(|_| numbers.below(1000).unwrap()).collect();
        let block: Vec<usize> = (0..BLOCK / SIZE).collect();
        assert_eq!(drawn[..64], block);
        assert_eq!(drawn[64..128], block);
        assert_eq!(drawn[128..], [0, 1]);
    }

    #[test]
    fn an_empty_list_and_a_missing_source_are_errors() {
        let mut numbers = Numbers::new();
        assert!(numbers.below(0).is_err());
        assert!(numbers.pick(&[]).is_err());
        assert_eq!(numbers.pick(&['x']), Ok('x'));
        assert_eq!(numbers.shuffle(&mut []), Ok(()));
        let mut numbers = Numbers::from_source(|| Err(Error::NoRandomNumbers));
        assert_eq!(numbers.below(2), Err(Error::NoRandomNumbers));
    }

    /// All 24 orders of four characters are equally likely.
    ///
    /// 240,000 draws give 10,000 for each on average, with a standard
    /// deviation of 98. The bound is ten times that, so a right method fails
    /// here with a probability below 10⁻²⁰.
    #[test]
    fn every_order_is_equally_likely() {
        let mut numbers = Numbers::new();
        let mut seen = std::collections::BTreeMap::new();
        for _ in 0..240_000 {
            let mut order = ['a', 'b', 'c', 'd'];
            numbers.shuffle(&mut order).unwrap();
            *seen.entry(order).or_insert(0u32) += 1;
        }
        assert_eq!(seen.len(), 24);
        for (order, count) in seen {
            assert!(count.abs_diff(10_000) < 980, "{order:?}: {count}");
        }
    }
}
