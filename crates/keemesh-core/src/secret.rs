//! Buffers for secrets (KDBX-08).
//!
//! The types of this module are overwritten when they are released, and their
//! debug output shows nothing of what they hold. They are used for the master
//! password, for every key from the composite key down to the keys of a single
//! file, for the decrypted payload and for attachments.
//!
//! Three properties matter beyond the overwriting itself:
//!
//! * A vector that grows moves its content to a new place and leaves the old
//!   one behind. [`SecretBytes`] grows by itself and overwrites the old place.
//! * A value on the stack is copied whenever it is moved. Keys therefore live
//!   on the heap, and only the pointer moves.
//! * Memory that is not available is an error, not the end of the program
//!   (KDBX-07).

use core::fmt;
use std::io;

use zeroize::Zeroize;

use crate::error::{Error, Result};

/// Smallest amount of memory a growing buffer asks for.
const FIRST_CAPACITY: usize = 256;

/// Bytes that are overwritten when they are released.
#[derive(Default)]
pub struct SecretBytes(Vec<u8>);

impl SecretBytes {
    /// An empty buffer.
    #[must_use]
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    /// An empty buffer with room for `capacity` bytes.
    ///
    /// # Errors
    ///
    /// [`Error::OutOfMemory`] if the memory is not available.
    pub fn with_capacity(capacity: usize) -> Result<Self> {
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(capacity)
            .map_err(|_| Error::OutOfMemory)?;
        Ok(Self(bytes))
    }

    /// A copy of `data`.
    ///
    /// # Errors
    ///
    /// [`Error::OutOfMemory`] if the memory is not available.
    pub fn copy_of(data: &[u8]) -> Result<Self> {
        let mut out = Self::with_capacity(data.len())?;
        out.0.extend_from_slice(data);
        Ok(out)
    }

    /// The content. The name makes every place visible at which a secret
    /// leaves its buffer.
    #[must_use]
    pub fn expose(&self) -> &[u8] {
        &self.0
    }

    /// The content, to be changed in place.
    #[must_use]
    pub fn expose_mut(&mut self) -> &mut [u8] {
        &mut self.0
    }

    /// Number of bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether there are no bytes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Appends `data`.
    ///
    /// # Errors
    ///
    /// [`Error::OutOfMemory`] if the memory is not available.
    pub fn extend(&mut self, data: &[u8]) -> Result<()> {
        self.reserve(data.len())?;
        self.0.extend_from_slice(data);
        Ok(())
    }

    /// Shortens the content to `len` bytes and overwrites the rest. Does
    /// nothing if the content is not longer than that.
    pub fn truncate(&mut self, len: usize) {
        if let Some(rest) = self.0.get_mut(len..) {
            rest.zeroize();
        }
        self.0.truncate(len);
    }

    /// Appends `count` zero bytes.
    pub(crate) fn extend_with_zeros(&mut self, count: usize) -> Result<()> {
        self.reserve(count)?;
        let len = self.0.len().checked_add(count).ok_or(Error::OutOfMemory)?;
        self.0.resize(len, 0);
        Ok(())
    }

    /// Makes room for `additional` more bytes. The capacity at least doubles,
    /// so that many small additions stay cheap.
    ///
    /// If there is no memory for that, it grows by a quarter, but never by
    /// just what is needed: then every further addition would copy everything
    /// again, and unpacking a large file with little memory would take hours
    /// instead of ending with an error.
    fn reserve(&mut self, additional: usize) -> Result<()> {
        let needed = self
            .0
            .len()
            .checked_add(additional)
            .ok_or(Error::OutOfMemory)?;
        if needed <= self.0.capacity() {
            return Ok(());
        }
        let capacity = self.0.capacity();
        let double = capacity.saturating_mul(2).max(FIRST_CAPACITY);
        let quarter = capacity.saturating_add(capacity / 4);
        let mut larger = Self::with_capacity(needed.max(double))
            .or_else(|_| Self::with_capacity(needed.max(quarter)))?;
        larger.0.extend_from_slice(&self.0);
        // The old place is overwritten when `larger`, which then holds it, is
        // released at the end of this function.
        core::mem::swap(&mut self.0, &mut larger.0);
        Ok(())
    }
}

impl From<Vec<u8>> for SecretBytes {
    /// Takes over a buffer without copying it.
    fn from(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }
}

impl Drop for SecretBytes {
    fn drop(&mut self) {
        // Overwrites the whole capacity, not only the used part.
        self.0.zeroize();
    }
}

impl fmt::Debug for SecretBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretBytes(..)")
    }
}

impl io::Write for SecretBytes {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.extend(data)
            .map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))?;
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Text that is overwritten when it is released, for example the master
/// password.
#[derive(Default)]
pub struct SecretText(String);

impl SecretText {
    /// The text. The name makes every place visible at which a secret leaves
    /// its buffer.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// Whether the text is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<String> for SecretText {
    /// Takes over a text without copying it.
    fn from(text: String) -> Self {
        Self(text)
    }
}

impl Drop for SecretText {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl fmt::Debug for SecretText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretText(..)")
    }
}

/// A key of `N` bytes that is overwritten when it is released.
pub struct SecretKey<const N: usize>(Box<[u8; N]>);

impl<const N: usize> SecretKey<N> {
    /// A key of zero bytes, to be filled in place through
    /// [`SecretKey::expose_mut`].
    #[must_use]
    pub fn zeroed() -> Self {
        Self(Box::new([0; N]))
    }

    /// A copy of `data`, or `None` if it does not have `N` bytes.
    #[must_use]
    pub fn copy_of(data: &[u8]) -> Option<Self> {
        let data: &[u8; N] = data.try_into().ok()?;
        let mut key = Self::zeroed();
        key.0.copy_from_slice(data);
        Some(key)
    }

    /// The key. The name makes every place visible at which a secret leaves
    /// its buffer.
    #[must_use]
    pub fn expose(&self) -> &[u8; N] {
        &self.0
    }

    /// The key, to be changed in place.
    #[must_use]
    pub fn expose_mut(&mut self) -> &mut [u8; N] {
        &mut self.0
    }
}

impl<const N: usize> Drop for SecretKey<N> {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl<const N: usize> fmt::Debug for SecretKey<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretKey(..)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    #[test]
    fn debug_output_shows_nothing() {
        let bytes = SecretBytes::from(b"visible".to_vec());
        let text = SecretText::from(String::from("visible"));
        let key = SecretKey::<7>::copy_of(b"visible").unwrap();
        let shown = format!("{bytes:?} {text:?} {key:?} {bytes:#?} {text:#?} {key:#?}");
        assert!(!shown.contains("visible"));
        assert!(!shown.contains("118"), "bytes as numbers: {shown}");
        assert!(!shown.contains('7'), "the length is shown: {shown}");
    }

    #[test]
    fn grows_and_keeps_its_content() {
        let mut bytes = SecretBytes::new();
        let mut expected = Vec::new();
        for i in 0..2000u32 {
            bytes.write_all(&i.to_le_bytes()).unwrap();
            expected.extend(i.to_le_bytes());
        }
        assert_eq!(bytes.expose(), expected);
        bytes.extend_with_zeros(3).unwrap();
        assert_eq!(bytes.len(), 8003);
        assert_eq!(bytes.expose()[8000..], [0; 3]);
        bytes.truncate(5);
        assert_eq!(bytes.expose(), &expected[..5]);
        bytes.truncate(100);
        assert_eq!(bytes.len(), 5);
    }

    #[test]
    fn memory_that_is_not_there_is_an_error() {
        let huge = usize::MAX / 2;
        assert_eq!(
            SecretBytes::with_capacity(huge).unwrap_err(),
            Error::OutOfMemory
        );
        let mut bytes = SecretBytes::from(vec![1; 10]);
        assert_eq!(bytes.extend_with_zeros(huge), Err(Error::OutOfMemory));
        assert_eq!(bytes.extend_with_zeros(usize::MAX), Err(Error::OutOfMemory));
        assert_eq!(bytes.expose(), [1; 10]);
    }

    #[test]
    fn a_key_has_exactly_its_size() {
        assert!(SecretKey::<4>::copy_of(&[1, 2, 3]).is_none());
        assert!(SecretKey::<4>::copy_of(&[1, 2, 3, 4, 5]).is_none());
        let mut key = SecretKey::<4>::copy_of(&[1, 2, 3, 4]).unwrap();
        key.expose_mut()[0] = 9;
        assert_eq!(key.expose(), &[9, 2, 3, 4]);
    }
}
