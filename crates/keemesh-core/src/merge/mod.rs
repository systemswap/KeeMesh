//! What two versions of the same database need before they can become one
//! (SYNC-15 to SYNC-25a).
//!
//! [`checksum`] tells the versions of an entry from each other, on every device
//! in the same way. [`repair`] gives every object an identifier of its own, so
//! that it can be found on the other side. [`merge_settings`] unites what the
//! files say about themselves.

mod checksum;
mod encoding;
mod lists;
mod log;
mod repair;
mod settings;
mod side;
mod unknown;

pub use checksum::{Checksum, checksum};
pub use log::ObjectKind;
pub use repair::{Repaired, repair};
pub use settings::{FileSettings, MergedSettings, merge_settings};
pub use side::Side;
