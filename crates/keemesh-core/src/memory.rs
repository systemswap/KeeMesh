//! Lists whose length is up to a file.
//!
//! The lists of the standard library end the program if there is no memory
//! left for them to grow. A file that is too large for this device must be an
//! error like any other, so that the user keeps what is open already
//! (KDBX-07).

use core::hash::Hash;
use std::collections::{HashMap, HashSet, TryReserveError};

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

/// Puts a value into a map. Returns the one that had the key before.
///
/// # Errors
///
/// [`Error::OutOfMemory`].
pub(crate) fn insert<K: Eq + Hash, V>(
    map: &mut HashMap<K, V>,
    key: K,
    value: V,
) -> Result<Option<V>> {
    map.try_reserve(1).map_err(out_of_memory)?;
    Ok(map.insert(key, value))
}

/// Puts a value into a set. Returns whether it is new.
///
/// # Errors
///
/// [`Error::OutOfMemory`].
pub(crate) fn add<K: Eq + Hash>(set: &mut HashSet<K>, value: K) -> Result<bool> {
    set.try_reserve(1).map_err(out_of_memory)?;
    Ok(set.insert(value))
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
    try_collect(items.into_iter().map(Ok))
}

/// A list of everything that an iterator gives, up to its first error.
///
/// # Errors
///
/// [`Error::OutOfMemory`] and those of the items.
pub(crate) fn try_collect<T>(items: impl IntoIterator<Item = Result<T>>) -> Result<Vec<T>> {
    let items = items.into_iter();
    let mut list = Vec::new();
    let least = items.size_hint().0;
    list.try_reserve_exact(least).map_err(out_of_memory)?;
    for item in items {
        push(&mut list, item?)?;
    }
    Ok(list)
}

/// A list of the same length with a copy of every item.
///
/// # Errors
///
/// [`Error::OutOfMemory`] and those of `copy`.
pub(crate) fn copy_each<T>(items: &[T], copy: impl Fn(&T) -> Result<T>) -> Result<Vec<T>> {
    try_collect(items.iter().map(copy))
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
