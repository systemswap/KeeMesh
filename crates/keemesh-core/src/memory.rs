//! Lists whose length is up to a file.
//!
//! The lists of the standard library end the program if there is no memory
//! left for them to grow. A file that is too large for this device must be an
//! error like any other, so that the user keeps what is open already
//! (KDBX-07).

use std::collections::TryReserveError;

use crate::error::{Error, Result};

/// Adds an item at the end of a list.
///
/// # Errors
///
/// [`Error::OutOfMemory`].
pub(crate) fn push<T>(list: &mut Vec<T>, item: T) -> Result<()> {
    list.try_reserve(1).map_err(out_of_memory)?;
    list.push(item);
    Ok(())
}

/// Adds bytes at the end of a list.
///
/// # Errors
///
/// [`Error::OutOfMemory`].
pub(crate) fn extend(list: &mut Vec<u8>, bytes: &[u8]) -> Result<()> {
    list.try_reserve(bytes.len()).map_err(out_of_memory)?;
    list.extend_from_slice(bytes);
    Ok(())
}

/// A list of everything that an iterator gives.
///
/// # Errors
///
/// [`Error::OutOfMemory`].
pub(crate) fn collect<T>(items: impl IntoIterator<Item = T>) -> Result<Vec<T>> {
    let mut list = Vec::new();
    for item in items {
        push(&mut list, item)?;
    }
    Ok(list)
}

/// A list of the same length with a copy of every item.
///
/// # Errors
///
/// [`Error::OutOfMemory`] and those of `copy`.
pub(crate) fn copy_each<T>(items: &[T], copy: impl Fn(&T) -> Result<T>) -> Result<Vec<T>> {
    let mut copies = Vec::new();
    copies
        .try_reserve_exact(items.len())
        .map_err(out_of_memory)?;
    for item in items {
        copies.push(copy(item)?);
    }
    Ok(copies)
}

/// A copy of bytes from a file.
///
/// # Errors
///
/// [`Error::OutOfMemory`].
pub(crate) fn copy_of(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut copy = Vec::new();
    copy.try_reserve_exact(bytes.len()).map_err(out_of_memory)?;
    copy.extend_from_slice(bytes);
    Ok(copy)
}

/// A copy of a text from a file.
///
/// # Errors
///
/// [`Error::OutOfMemory`].
pub(crate) fn copy_of_text(text: &str) -> Result<String> {
    let mut copy = String::new();
    copy.try_reserve_exact(text.len()).map_err(out_of_memory)?;
    copy.push_str(text);
    Ok(copy)
}

/// Gives back the memory that a list does not need after it got new items.
/// `before` is how many it had.
///
/// An element with a list can occur many times, and all of them fill the same
/// list. It could have to be copied every time it is cut, so that happens
/// only once.
pub(crate) fn trim<T>(list: &mut Vec<T>, before: usize) {
    if before == 0 {
        list.shrink_to_fit();
    }
}

/// The error for a list that could not grow.
pub(crate) fn out_of_memory(_: TryReserveError) -> Error {
    Error::OutOfMemory
}
