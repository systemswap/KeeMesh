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
