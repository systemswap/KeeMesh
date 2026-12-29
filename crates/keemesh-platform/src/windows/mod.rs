//! The implementations for Windows.
//!
//! Every call of the system is in one of these modules, behind a function that is
//! safe to use. All names and paths are UTF-16 on the way there and back.

mod error;
mod file_number;
mod open;

pub(crate) use error::system_error;
pub(crate) use file_number::number_of;
pub(crate) use open::{check_writable, open_for_a_look, open_to_overwrite, open_unwritten};
