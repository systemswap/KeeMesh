//! What two versions of the same database need before they can become one
//! (SYNC-15 to SYNC-25a).
//!
//! [`checksum`] tells the versions of an entry from each other, on every device
//! in the same way. [`repair`] gives every object an identifier of its own, so
//! that it can be found on the other side.

mod checksum;
mod encoding;
mod log;
mod repair;

pub use checksum::{Checksum, checksum};
pub use log::ObjectKind;
pub use repair::{Repaired, repair};
