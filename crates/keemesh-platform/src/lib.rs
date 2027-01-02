//! Interfaces of KeeMesh to the operating system and their implementations.
//!
//! Every capability is a trait, so that the application logic can be tested
//! without a real system. [`testing`] has the doubles for that. What needs no
//! double, such as the folders of the program, is a function.
//!
//! The crate can be built for every platform. Where a capability is not
//! implemented yet, its function returns [`std::io::ErrorKind::Unsupported`].

// The allocator and the calls of Windows are the exceptions. Each of them says
// why it is safe.
#![deny(unsafe_code)]

mod clipboard;
mod dialog;
mod events;
pub mod files;
mod instance;
mod language;
#[cfg(target_os = "linux")]
mod linux;
mod memory;
mod moment;
mod paths;
mod secret_store;
mod start;
#[cfg(any(target_os = "linux", windows))]
mod system_clipboard;
pub mod testing;
mod trash;
mod web;
#[cfg(windows)]
mod windows;

pub use clipboard::{Clipboard, system_clipboard};
pub use dialog::{DialogRequest, FileDialog, FileFilter, system_file_dialog};
pub use events::{Delay, SystemEvent, SystemEvents, SystemNews, system_events};
pub use instance::{Handover, Handovers, Instance, Request, Start, StartError, StartMark, claim};
pub use language::system_language;
pub use memory::{WipingAllocator, forbid_memory_dumps};
pub use moment::Moment;
pub use paths::AppPaths;
pub use secret_store::{Asking, SecretStore, SecretStoreError, system_secret_store};
pub use start::{attach_terminal, show_failure};
pub use trash::{Trash, system_trash};
pub use web::{WebAddress, open_web_address};
