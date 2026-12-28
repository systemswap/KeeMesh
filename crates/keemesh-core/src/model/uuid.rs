//! The identifiers of groups, entries and icons.

use core::fmt;

use crate::{crypto::random_bytes, error::Result};

/// The identifier of a group, an entry or a custom icon.
///
/// It is what other devices and other programs recognise an object by, so it
/// never changes. The one that consists of zeros stands for "none".
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Uuid([u8; 16]);

impl Uuid {
    /// The identifier that stands for "none".
    pub const ZERO: Uuid = Uuid([0; 16]);

    /// The identifier with these bytes.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// A new random identifier of version 4 (RFC 9562).
    ///
    /// # Errors
    ///
    /// [`crate::Error::NoRandomNumbers`] if the operating system gives none.
    pub fn new_random() -> Result<Self> {
        let [a, b, c, d, e, f, version, g, variant, rest @ ..] = random_bytes::<16>()?;
        let [h, i, j, k, l, m, n] = rest;
        Ok(Self([
            a,
            b,
            c,
            d,
            e,
            f,
            version & 0x0F | 0x40,
            g,
            variant & 0x3F | 0x80,
            h,
            i,
            j,
            k,
            l,
            m,
            n,
        ]))
    }

    /// The bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    /// Whether this is [`Uuid::ZERO`].
    #[must_use]
    pub fn is_zero(&self) -> bool {
        *self == Self::ZERO
    }
}

impl fmt::Debug for Uuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_ones_are_different_and_of_version_4() {
        let first = Uuid::new_random().unwrap();
        let second = Uuid::new_random().unwrap();
        assert_ne!(first, second);
        for uuid in [first, second] {
            assert_eq!(uuid.as_bytes()[6] >> 4, 4);
            assert_eq!(uuid.as_bytes()[8] >> 6, 2);
            assert!(!uuid.is_zero());
        }
        assert!(Uuid::ZERO.is_zero());
    }

    #[test]
    fn shown_as_hexadecimal_digits() {
        let uuid = Uuid::from_bytes([0x0A; 16]);
        assert_eq!(format!("{uuid:?}"), "0a".repeat(16));
    }
}
